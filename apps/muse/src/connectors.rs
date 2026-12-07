//! Calendar and mail: the two connector pages, in one place.
//!
//! Both pages are the same shape as the Memory page — a credential sheet, one
//! read, one sentence and a row per answer — and both wires are the crates
//! that already own them: `muse-calendar` (CalDAV reads, and creation staged
//! locally then approved as the exact bytes) and `muse-mail` (IMAP reads, and
//! SMTP send staged then approved).
//!
//! **Credentials live in this process only.** There is no credential store, no
//! config file, no keyring and no environment variable: the reader types the
//! endpoint, user name and password, [`link_calendar`]/[`link_mail`] keep them
//! in a `Mutex` for the session, and [`forget_calendar`]/[`forget_mail`] clear
//! them (overwriting the bytes before the `String` is released). Nothing here
//! serializes a password: the held states the two windows paint carry the host
//! and user name, never the secret, and the crate error text this module passes
//! through is the crates' own, which never renders one either.

use std::sync::{Arc, Mutex, OnceLock};

/// How far the agenda reads: the next seven days, the crate's own bound is 31.
pub(crate) const AGENDA_DAYS: i64 = 7;
/// Calendars read per agenda read. Bounded so a big account cannot stall the
/// worker for minutes; the sentence says how many were read.
const MAX_CALENDARS: usize = 8;
/// Rows the page paints at most, newest first, after merging calendars.
const MAX_ROWS: usize = 60;
/// The crate's own inbox bound.
const MAX_INBOX: u32 = muse_mail::MAX_LIST;

/// One event on the agenda.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct CalendarRow {
    pub title: String,
    pub when: String,
    pub calendar: String,
}

/// An event creation staged in memory, before any request exists.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct CalendarStage {
    pub title: String,
    pub when: String,
    pub calendar: String,
    /// The exact calendar path the approving `PUT` will target, so the page
    /// previews the destination rather than only its name.
    pub calendar_path: String,
}

/// One calendar the service named, as the picker offers it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct CalendarChoice {
    pub name: String,
    pub path: String,
}

/// The calendar page's state. No field holds a password.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldCalendar {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub path: String,
    pub linked: bool,
    pub rows: Vec<CalendarRow>,
    pub calendars: u64,
    pub unread: u64,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// The calendars discovery named, in the service's order: the picker's
    /// options. Empty until a read has named them.
    pub choices: Vec<CalendarChoice>,
    /// The path the picker holds. It travels into the staged draft, and the
    /// approving `PUT` uses exactly that path.
    pub selected: String,
    pub staged: Option<CalendarStage>,
    pub added: Option<String>,
    /// A staging press's refusal, kept apart from `error` (the agenda read) so
    /// a draft that was refused never reads as a failed read.
    pub stage_error: Option<String>,
    /// An approval press's refusal, kept apart from both for the same reason.
    pub add_error: Option<String>,
}

/// One message's real plain-text body, as the crate fetched it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct MailBody {
    pub uid: u32,
    pub from: String,
    pub subject: String,
    pub text: String,
    pub bytes: u64,
    pub truncated: bool,
}

/// One message header from the inbox.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct MailRow {
    pub from: String,
    pub subject: String,
    pub date: String,
    pub uid: u32,
}

/// A message staged in memory, before any socket opens.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct MailStage {
    pub to: String,
    pub subject: String,
    pub bytes: u64,
}

/// The mail page's state. No field holds a password.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldMail {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub linked: bool,
    pub rows: Vec<MailRow>,
    pub inbox: String,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// The message the reader opened, with the body the crate fetched. It is
    /// kept apart from `error` (the inbox read) so the two failures cannot be
    /// mistaken for each other.
    pub body: Option<MailBody>,
    pub opening: bool,
    pub open_error: Option<String>,
    pub staged: Option<MailStage>,
    pub sent: Option<String>,
    /// A staging press's refusal, kept apart from `error` (the inbox read).
    pub stage_error: Option<String>,
    /// A send press's refusal, kept apart from both.
    pub send_error: Option<String>,
}

/// Credentials for one session, kept apart from the paintable state so no
/// serialization of a held page can ever carry them.
struct CalendarSecret {
    account: muse_calendar::CalendarAccount,
    password: String,
    /// The calendars the last discovery named, in the service's order.
    calendars: Vec<muse_calendar::CalendarInfo>,
    /// The creation staged by [`stage_calendar_event`], before approval.
    pending: Option<muse_calendar::PendingCreate>,
    /// The one client this session stages and approves with. A staged draft
    /// lives in its client's own queue, so approval must reach the same client
    /// or the handle is unknown to it.
    client: Arc<muse_calendar::CalendarClient>,
}

struct MailSecret {
    account: muse_mail::MailAccount,
    password: String,
    pending: Option<muse_mail::PendingDraft>,
}

fn calendar_secret() -> &'static Mutex<Option<CalendarSecret>> {
    static SECRET: OnceLock<Mutex<Option<CalendarSecret>>> = OnceLock::new();
    SECRET.get_or_init(|| Mutex::new(None))
}

fn mail_secret() -> &'static Mutex<Option<MailSecret>> {
    static SECRET: OnceLock<Mutex<Option<MailSecret>>> = OnceLock::new();
    SECRET.get_or_init(|| Mutex::new(None))
}

fn calendar_store() -> &'static Mutex<HeldCalendar> {
    static HELD: OnceLock<Mutex<HeldCalendar>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HeldCalendar::default()))
}

fn mail_store() -> &'static Mutex<HeldMail> {
    static HELD: OnceLock<Mutex<HeldMail>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HeldMail::default()))
}

/// The held calendar state, for the native page, the web view and the boot
/// payload. It carries no secret.
pub(crate) fn calendar_snapshot() -> HeldCalendar {
    calendar_store()
        .lock()
        .map(|held| held.clone())
        .unwrap_or_default()
}

/// Replace the held calendar state with what a read or a press just produced.
pub(crate) fn calendar_cache(held: HeldCalendar) {
    if let Ok(mut store) = calendar_store().lock() {
        *store = held;
    }
}

/// The held mail state, for the native page, the web view and the boot payload.
pub(crate) fn mail_snapshot() -> HeldMail {
    mail_store()
        .lock()
        .map(|held| held.clone())
        .unwrap_or_default()
}

/// Replace the held mail state with what a read or a press just produced.
pub(crate) fn mail_cache(held: HeldMail) {
    if let Ok(mut store) = mail_store().lock() {
        *store = held;
    }
}

/// Overwrite a secret's bytes before the allocation is released. Not a
/// cryptographic guarantee against a core dump, but it keeps the password out
/// of memory the process no longer needs.
fn wipe(text: &mut String) {
    unsafe {
        for byte in text.as_bytes_mut() {
            std::ptr::write_volatile(byte, 0);
        }
    }
    text.clear();
}

/// Whether a password is held for this session right now.
pub(crate) fn calendar_linked() -> bool {
    calendar_secret()
        .lock()
        .map(|secret| secret.is_some())
        .unwrap_or(false)
}

pub(crate) fn mail_linked() -> bool {
    mail_secret()
        .lock()
        .map(|secret| secret.is_some())
        .unwrap_or(false)
}

/// A port the reader typed, defaulting when the box is empty.
fn parse_port(text: &str, default: u16) -> Result<u16, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(default);
    }
    match trimmed.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err("The port must be a number between 1 and 65535.".to_owned()),
    }
}

/// Link a calendar for this session: validate the sheet, keep the password in
/// memory only, and drop anything the previous link held. No request is made.
pub(crate) fn link_calendar(
    host: &str,
    port: &str,
    username: &str,
    path: &str,
    password: &str,
) -> Result<HeldCalendar, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("Type the calendar server's host first.".to_owned());
    }
    if host.chars().any(|c| c.is_whitespace() || c == '\0') || host.len() > 253 {
        return Err("The host is one server name, without spaces.".to_owned());
    }
    let port = parse_port(port, 443)?;
    let username = username.trim();
    if username.is_empty() {
        return Err("Type the calendar account's user name first.".to_owned());
    }
    if username.contains('\0') || username.len() > 253 {
        return Err("That user name is longer than this page accepts.".to_owned());
    }
    let path = if path.trim().is_empty() {
        "/".to_owned()
    } else {
        path.trim().to_owned()
    };
    if !path.starts_with('/') || path.contains('\0') || path.len() > 512 {
        return Err("The calendar path is an absolute path like /remote.php/dav/.".to_owned());
    }
    if password.is_empty() {
        return Err("Type the password for this account.".to_owned());
    }
    if password.len() > 1024 {
        return Err("That password is longer than this page accepts.".to_owned());
    }
    let account = muse_calendar::CalendarAccount {
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        base_path: path.clone(),
    };
    if let Ok(mut secret) = calendar_secret().lock() {
        if let Some(mut old) = secret.take() {
            wipe(&mut old.password);
        }
        *secret = Some(CalendarSecret {
            account,
            password: password.to_owned(),
            calendars: Vec::new(),
            pending: None,
            client: Arc::new(muse_calendar::CalendarClient::new()),
        });
    }
    let mut held = HeldCalendar {
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        path,
        linked: true,
        ..HeldCalendar::default()
    };
    held.error = None;
    calendar_cache(held.clone());
    Ok(held)
}

/// Forget the calendar credentials and everything read with them.
pub(crate) fn forget_calendar() -> HeldCalendar {
    if let Ok(mut secret) = calendar_secret().lock()
        && let Some(mut old) = secret.take()
    {
        wipe(&mut old.password);
    }
    let held = HeldCalendar::default();
    calendar_cache(held.clone());
    held
}

/// Link a mailbox for this session: validate the sheet and keep the password in
/// memory only. No socket opens here.
pub(crate) fn link_mail(
    host: &str,
    port: &str,
    username: &str,
    password: &str,
) -> Result<HeldMail, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("Type the mail server's host first.".to_owned());
    }
    if host.chars().any(|c| c.is_whitespace() || c == '\0') || host.len() > 253 {
        return Err("The host is one server name, without spaces.".to_owned());
    }
    let port = parse_port(port, 993)?;
    let username = username.trim();
    if username.is_empty() {
        return Err("Type the mail account's user name first.".to_owned());
    }
    if username.contains('\0') || username.len() > 253 {
        return Err("That user name is longer than this page accepts.".to_owned());
    }
    if password.is_empty() {
        return Err("Type the password for this account.".to_owned());
    }
    if password.len() > 1024 {
        return Err("That password is longer than this page accepts.".to_owned());
    }
    let account = muse_mail::MailAccount::new(host, port, username);
    if let Ok(mut secret) = mail_secret().lock() {
        if let Some(mut old) = secret.take() {
            wipe(&mut old.password);
            if let Some(pending) = old.pending.take() {
                muse_mail::deny_send(pending.id);
            }
        }
        *secret = Some(MailSecret {
            account,
            password: password.to_owned(),
            pending: None,
        });
    }
    let held = HeldMail {
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        linked: true,
        ..HeldMail::default()
    };
    mail_cache(held.clone());
    Ok(held)
}

/// Forget the mail credentials, the staged message and the rows.
pub(crate) fn forget_mail() -> HeldMail {
    if let Ok(mut secret) = mail_secret().lock()
        && let Some(mut old) = secret.take()
    {
        wipe(&mut old.password);
        if let Some(pending) = old.pending.take() {
            muse_mail::deny_send(pending.id);
        }
    }
    let held = HeldMail::default();
    mail_cache(held.clone());
    held
}

/// Civil date to days since the epoch. Howard Hinnant's algorithm, so a date the
/// reader typed becomes the crate's own epoch without a date-time dependency.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since the epoch to a civil date.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Read one `YYYY-MM-DDTHH:MM` (also accepting a space) as UTC epoch seconds.
/// The page asks for UTC outright rather than guessing a zone it cannot know.
pub(crate) fn parse_utc(text: &str) -> Option<i64> {
    let text = text.trim();
    let (date, time) = text.split_once(['T', ' '])?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60)
}

/// The page's own rendering of an instant: `2026-12-01 09:00 UTC`, or `all day`
/// for a date-only entry, which keeps a fact the reader needs.
pub(crate) fn utc_label(epoch: i64, all_day: bool) -> String {
    let (year, month, day) = civil_from_days(epoch.div_euclid(86_400));
    if all_day {
        return format!("{year:04}-{month:02}-{day:02} · all day");
    }
    let secs = epoch.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// Now, as the crate counts time.
fn now_utc() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Read the agenda for the next [`AGENDA_DAYS`] from every calendar the service
/// names (bounded). Blocking: call it on a worker, never on the app's loop.
pub(crate) fn read_calendar_agenda() -> HeldCalendar {
    let Some((account, password)) = calendar_secret().lock().ok().and_then(|secret| {
        secret
            .as_ref()
            .map(|secret| (secret.account.clone(), secret.password.clone()))
    }) else {
        let mut held = calendar_snapshot();
        held.busy = false;
        held.loaded = true;
        held.error =
            Some("Link a calendar first: this page keeps no credentials of its own.".to_owned());
        return held;
    };
    let client = muse_calendar::CalendarClient::new();
    let mut held = calendar_snapshot();
    held.linked = true;
    held.busy = false;
    held.loaded = true;
    held.added = None;
    held.rows.clear();
    held.unread = 0;
    held.calendars = 0;
    match client.calendars(&account, &password) {
        Ok(calendars) => {
            if let Ok(mut secret) = calendar_secret().lock()
                && let Some(secret) = secret.as_mut()
            {
                secret.calendars = calendars.clone();
            }
            let from = now_utc();
            let to = from + AGENDA_DAYS * 86_400;
            let mut rows: Vec<(i64, CalendarRow)> = Vec::new();
            let mut read = 0u64;
            let mut first_error: Option<String> = None;
            for calendar in calendars.iter().take(MAX_CALENDARS) {
                match client.events(&account, &password, &calendar.path, from, to) {
                    Ok(events) => {
                        read += 1;
                        for event in events {
                            rows.push((
                                event.start_utc,
                                CalendarRow {
                                    title: event.title,
                                    when: utc_label(event.start_utc, event.all_day),
                                    calendar: calendar.name.clone(),
                                },
                            ));
                        }
                    }
                    Err(failure) => {
                        held.unread += 1;
                        first_error.get_or_insert_with(|| failure.to_string());
                    }
                }
            }
            rows.sort_by_key(|(start, _)| *start);
            held.calendars = read;
            held.choices = calendars
                .iter()
                .take(MAX_CALENDARS)
                .map(|calendar| CalendarChoice {
                    name: calendar.name.clone(),
                    path: calendar.path.clone(),
                })
                .collect();
            // Keep a pick that is still offered; otherwise the first calendar
            // the service named is the page's starting target.
            if !held
                .choices
                .iter()
                .any(|choice| choice.path == held.selected)
            {
                held.selected = held
                    .choices
                    .first()
                    .map(|choice| choice.path.clone())
                    .unwrap_or_default();
            }
            held.rows = rows
                .into_iter()
                .map(|(_, row)| row)
                .take(MAX_ROWS)
                .collect();
            // Nothing read at all is the one case where the read's own failure
            // is the page's sentence; a partial read says how many in `unread`
            // and keeps the rows it did get.
            held.error = if read == 0 { first_error } else { None };
        }
        Err(failure) => {
            held.error = Some(failure.to_string());
        }
    }
    calendar_cache(held.clone());
    held
}

/// Stage one event creation in memory. The crate validates and builds the exact
/// bytes; nothing is sent until [`add_calendar_event`] approves them.
pub(crate) fn stage_calendar_event(
    title: &str,
    start: &str,
    end: &str,
    description: &str,
    calendar: &str,
) -> Result<HeldCalendar, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Type the event's title first.".to_owned());
    }
    if title.chars().count() > 200 || title.contains('\0') {
        return Err("That title is longer than 200 characters.".to_owned());
    }
    let start_utc = parse_utc(start)
        .ok_or_else(|| "The start is a UTC time like 2026-12-01T09:00.".to_owned())?;
    let end_utc =
        parse_utc(end).ok_or_else(|| "The end is a UTC time like 2026-12-01T10:00.".to_owned())?;
    if end_utc <= start_utc {
        return Err("The end has to come after the start.".to_owned());
    }
    let mut held = calendar_snapshot();
    if !calendar_linked() {
        return Err("Link a calendar first: this page keeps no credentials of its own.".to_owned());
    }
    let mut locked = calendar_secret()
        .lock()
        .map_err(|_| "The calendar session is unavailable.".to_owned())?;
    let secret = locked.as_mut().ok_or_else(|| {
        "Link a calendar first: this page keeps no credentials of its own.".to_owned()
    })?;
    if secret.calendars.is_empty() {
        return Err("Read the agenda first: the service names its calendars there.".to_owned());
    }
    // The picker names the target. With no explicit choice, the path already
    // selected, or else the first the service named; a path the service did
    // not name is refused here rather than on the wire.
    let wanted = calendar.trim();
    let picked = if wanted.is_empty() {
        secret
            .calendars
            .iter()
            .find(|entry| entry.path == held.selected)
            .or_else(|| secret.calendars.first())
    } else {
        match secret.calendars.iter().find(|entry| entry.path == wanted) {
            Some(entry) => Some(entry),
            None => {
                return Err(
                    "That calendar is not one this account named; read the agenda again."
                        .to_owned(),
                );
            }
        }
    };
    let Some(picked) = picked else {
        return Err("Read the agenda first: the service names its calendars there.".to_owned());
    };
    let calendar_path = picked.path.clone();
    let calendar_name = picked.name.clone();
    let draft = muse_calendar::CalendarDraft {
        calendar_path: calendar_path.clone(),
        title: title.to_owned(),
        start_utc,
        end_utc,
        description: description.trim().to_owned(),
    };
    let pending = secret
        .client
        .queue_create(draft)
        .map_err(|failure| failure.to_string())?;
    let stage = CalendarStage {
        title: title.to_owned(),
        when: format!(
            "{} → {}",
            utc_label(start_utc, false),
            utc_label(end_utc, false)
        ),
        calendar: calendar_name,
        calendar_path: calendar_path.clone(),
    };
    // One staged creation at a time: restaging drops the previous handle so an
    // orphaned draft cannot be approved by a later press.
    if let Some(old) = secret.pending.take() {
        secret.client.deny_create(&old);
    }
    secret.pending = Some(pending);
    held.linked = true;
    held.selected = calendar_path;
    held.staged = Some(stage);
    held.added = None;
    held.stage_error = None;
    held.add_error = None;
    drop(locked);
    calendar_cache(held.clone());
    Ok(held)
}

/// Approve the staged creation: exactly one `PUT` of the bytes staged, then the
/// agenda read again, because the receipt is not the event being listed.
pub(crate) fn add_calendar_event() -> HeldCalendar {
    let mut held = calendar_snapshot();
    let Some((account, password, pending, client)) =
        calendar_secret().lock().ok().and_then(|mut secret| {
            let secret = secret.as_mut()?;
            Some((
                secret.account.clone(),
                secret.password.clone(),
                secret.pending.take()?,
                secret.client.clone(),
            ))
        })
    else {
        // The staged handle is gone, so the preview must not stay pressable:
        // clear it, say why, and cache that -- the native page paints from the
        // cache, and a press that paints nothing is a press that looks ignored.
        held.staged = None;
        held.add_error = Some("Nothing is staged: stage an event first.".to_owned());
        held.busy = false;
        calendar_cache(held.clone());
        return held;
    };
    match client.approve_create(&account, &password, &pending) {
        Ok(receipt) => {
            held.staged = None;
            held.added = Some(receipt.href);
            held.add_error = None;
        }
        Err(failure) => {
            // The handle was consumed by the attempt, so the draft cannot be
            // approved again: drop the preview and keep the failure's words.
            held.staged = None;
            held.add_error = Some(failure.to_string());
        }
    }
    let mut read = read_calendar_agenda();
    // The approval's own failure keeps its words, in its own field: the re-read
    // cannot carry them, and a press that failed must not paint as a clean
    // agenda or as a failed read.
    read.added = held.added.take();
    read.add_error = held.add_error.take();
    // The draft was consumed by the attempt, so its preview goes with it.
    read.staged = None;
    calendar_cache(read.clone());
    read
}

/// Read the inbox headers. Blocking: call it on a worker.
pub(crate) fn read_mail_inbox() -> HeldMail {
    let Some((account, password)) = mail_secret().lock().ok().and_then(|secret| {
        secret
            .as_ref()
            .map(|secret| (secret.account.clone(), secret.password.clone()))
    }) else {
        let mut held = mail_snapshot();
        held.busy = false;
        held.loaded = true;
        held.error =
            Some("Link a mailbox first: this page keeps no credentials of its own.".to_owned());
        return held;
    };
    let mut held = mail_snapshot();
    held.linked = true;
    held.busy = false;
    held.loaded = true;
    held.sent = None;
    held.rows.clear();
    held.inbox = "INBOX".to_owned();
    match muse_mail::MailClient::list(&account, &password, "INBOX", MAX_INBOX) {
        Ok(envelopes) => {
            held.rows = envelopes
                .into_iter()
                .map(|envelope| MailRow {
                    from: envelope.from,
                    subject: if envelope.subject.trim().is_empty() {
                        "(no subject)".to_owned()
                    } else {
                        envelope.subject
                    },
                    date: envelope.date,
                    uid: envelope.uid,
                })
                .collect();
            held.error = None;
        }
        Err(failure) => {
            held.error = Some(failure.to_string());
        }
    }
    mail_cache(held.clone());
    held
}

/// Fetch one message's plain-text body through the crate. Blocking: call it on
/// a worker. The selection, the fetch and the failure are kept apart from the
/// inbox read, so "the body could not be read" never reads as "no mail".
pub(crate) fn open_mail_message(uid: u32) -> HeldMail {
    let mut held = mail_snapshot();
    let Some((account, password)) = mail_secret().lock().ok().and_then(|secret| {
        secret
            .as_ref()
            .map(|secret| (secret.account.clone(), secret.password.clone()))
    }) else {
        held.opening = false;
        held.body = None;
        held.open_error =
            Some("Link a mailbox first: this page keeps no credentials of its own.".to_owned());
        mail_cache(held.clone());
        return held;
    };
    let header = held.rows.iter().find(|row| row.uid == uid).cloned();
    held.linked = true;
    match muse_mail::MailClient::read_text(&account, &password, "INBOX", uid) {
        Ok(message) => {
            held.opening = false;
            held.open_error = None;
            held.body = Some(MailBody {
                uid,
                from: header
                    .as_ref()
                    .map(|row| row.from.clone())
                    .unwrap_or_default(),
                subject: header
                    .as_ref()
                    .map(|row| row.subject.clone())
                    .unwrap_or_else(|| "(not in the current listing)".to_owned()),
                bytes: message.text.len() as u64,
                text: message.text,
                truncated: message.truncated,
            });
        }
        Err(failure) => {
            held.opening = false;
            held.body = None;
            held.open_error = Some(failure.to_string());
        }
    }
    mail_cache(held.clone());
    held
}

/// The body pane's one sentence: reading, the crate's failure, or the message
/// that was fetched. Distinct from the inbox sentence on purpose.
pub(crate) fn mail_body_sentence(held: &HeldMail) -> String {
    if held.opening {
        return "Reading the message…".to_owned();
    }
    if let Some(error) = &held.open_error {
        return format!("The message could not be read: {error}");
    }
    match &held.body {
        Some(body) => {
            let mut line = format!(
                "Message {} — {} — {} bytes of plain text.",
                body.uid, body.subject, body.bytes
            );
            if body.truncated {
                line.push_str(" The service capped the body.");
            }
            line
        }
        None => "No message is open.".to_owned(),
    }
}

/// Stage one outbound message in memory; the crate validates the recipient,
/// subject and body and builds the exact bytes. Nothing opens a socket.
pub(crate) fn stage_mail(to: &str, subject: &str, body: &str) -> Result<HeldMail, String> {
    let mut held = mail_snapshot();
    if !mail_linked() {
        return Err("Link a mailbox first: this page keeps no credentials of its own.".to_owned());
    }
    let draft = muse_mail::MailDraft::new(to.trim(), subject.trim(), body)
        .map_err(|failure| failure.to_string())?;
    let pending = muse_mail::queue_send(draft).map_err(|failure| failure.to_string())?;
    let stage = MailStage {
        to: pending_text(&pending, 0),
        subject: pending_text(&pending, 1),
        bytes: pending.bytes().len() as u64,
    };
    let mut locked = mail_secret()
        .lock()
        .map_err(|_| "The mail session is unavailable.".to_owned())?;
    let secret = locked.as_mut().ok_or_else(|| {
        "Link a mailbox first: this page keeps no credentials of its own.".to_owned()
    })?;
    if let Some(old) = secret.pending.take() {
        muse_mail::deny_send(old.id);
    }
    secret.pending = Some(pending);
    held.linked = true;
    held.staged = Some(stage);
    held.sent = None;
    held.stage_error = None;
    held.send_error = None;
    drop(locked);
    mail_cache(held.clone());
    Ok(held)
}

/// One field of a staged draft's exact bytes. The bytes are
/// `to\nsubject\nbody`, so the preview the reader approves is the message. Only
/// the fields the preview prints are lifted out: the body stays in the pending
/// draft rather than being copied into the paintable state.
fn pending_text(pending: &muse_mail::PendingDraft, index: usize) -> String {
    let bytes = pending.bytes();
    let text = String::from_utf8_lossy(bytes);
    text.splitn(3, '\n')
        .nth(index)
        .unwrap_or_default()
        .to_owned()
}

/// Approve the staged message: exactly one SMTP send of the approved bytes,
/// then the inbox read again.
pub(crate) fn send_mail() -> HeldMail {
    let mut held = mail_snapshot();
    let Some((account, password, pending)) = mail_secret().lock().ok().and_then(|mut secret| {
        let secret = secret.as_mut()?;
        Some((
            secret.account.clone(),
            secret.password.clone(),
            secret.pending.take()?,
        ))
    }) else {
        held.staged = None;
        held.send_error = Some("Nothing is staged: stage a message first.".to_owned());
        held.busy = false;
        mail_cache(held.clone());
        return held;
    };
    match muse_mail::approve_send(&account, &password, &pending) {
        Ok(receipt) => {
            held.staged = None;
            held.sent = Some(receipt.server_reply);
            held.send_error = None;
        }
        Err(failure) => {
            // One approval per staged message: the queue entry is consumed even
            // when the send fails, so the preview goes with it.
            held.staged = None;
            held.send_error = Some(failure.to_string());
        }
    }
    let mut read = read_mail_inbox();
    // The send's own failure keeps its words, in its own field: the re-read
    // never carries them, and a send that failed must not paint as a clean
    // inbox or as a failed read.
    read.sent = held.sent.take();
    read.send_error = held.send_error.take();
    // One approval per staged message: the preview goes with the queue entry.
    read.staged = None;
    mail_cache(read.clone());
    read
}

/// The calendar page's one sentence: what was read, what could not be, or why
/// there is nothing. Both windows print this, so they cannot disagree.
pub(crate) fn calendar_sentence(held: &HeldCalendar) -> String {
    if held.busy {
        return "Reading the agenda…".to_owned();
    }
    // A press's own refusal is never painted as a failed read: staging and
    // approval each keep their words (and their verb) in their own field.
    if let Some(error) = &held.stage_error {
        return format!("The event could not be staged: {error}");
    }
    if let Some(error) = &held.add_error {
        return format!("The event could not be added: {error}");
    }
    if let Some(error) = &held.error {
        return format!("The calendar read did not finish: {error}");
    }
    if !held.linked {
        return "No calendar linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down."
            .to_owned();
    }
    let mut line = if !held.loaded {
        format!(
            "Linked to {} as {}. Press Read again to fetch the next {} days.",
            held.host, held.username, AGENDA_DAYS
        )
    } else if held.rows.is_empty() && held.calendars == 0 {
        // Nothing read is not the same as nothing scheduled: say which it is.
        "The service named no calendars on this account.".to_owned()
    } else if held.rows.is_empty() {
        format!(
            "No events in the next {} days across {} calendar(s).",
            AGENDA_DAYS, held.calendars
        )
    } else {
        format!(
            "{} event(s) in the next {} days across {} calendar(s).",
            held.rows.len(),
            AGENDA_DAYS,
            held.calendars
        )
    };
    if held.unread > 0 {
        line.push_str(&format!(
            " {} calendar(s) could not be read and are not counted.",
            held.unread
        ));
    }
    if let Some(staged) = &held.staged {
        line.push_str(&format!(
            " Staged “{}” on {} ({}). Nothing has been sent yet: press Add to calendar to approve it.",
            staged.title, staged.calendar, staged.when
        ));
    }
    if held.added.is_some() {
        line.push_str(
            " The service accepted the event; the agenda was read again to prove it is listed.",
        );
    }
    line
}

/// The mail page's one sentence, shared by both windows.
pub(crate) fn mail_sentence(held: &HeldMail) -> String {
    if held.busy {
        return "Reading the mailbox…".to_owned();
    }
    // A press's own refusal, never the read's.
    if let Some(error) = &held.stage_error {
        return format!("The message could not be staged: {error}");
    }
    if let Some(error) = &held.send_error {
        return format!("The message could not be sent: {error}");
    }
    if let Some(error) = &held.error {
        return format!("The mail read did not finish: {error}");
    }
    if !held.linked {
        return "No mailbox linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down."
            .to_owned();
    }
    let mut line = if !held.loaded {
        format!(
            "Linked to {} as {}. Press Read again to fetch the newest {} messages.",
            held.host, held.username, MAX_INBOX
        )
    } else if held.rows.is_empty() {
        format!("No messages in {}.", held.inbox)
    } else {
        format!("{} message(s) in {}.", held.rows.len(), held.inbox)
    };
    if let Some(staged) = &held.staged {
        line.push_str(&format!(
            " Staged a {} byte message to {} with the subject “{}”. Nothing has been sent yet: press Send message to approve it.",
            staged.bytes, staged.to, staged.subject
        ));
    }
    if let Some(reply) = &held.sent {
        line.push_str(&format!(" The server accepted the message: {reply}."));
    }
    line
}

// -- notes ------------------------------------------------------------------

/// One row of the notes listing: the title and a first-line preview, both the
/// note's own text.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct NoteRow {
    pub id: u64,
    pub title: String,
    pub preview: String,
    /// `2026-12-01 09:00 UTC`, the store's own updated instant.
    pub updated: String,
    pub chars: u64,
}

/// One note as the detail pane shows it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct NoteView {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub updated: String,
}

/// The notes page's state. Notes are the app's own file, so there is no
/// credential here at all.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldNotes {
    pub rows: Vec<NoteRow>,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// The selected note, kept apart from `error` (the listing) so a note that
    /// could not be read never reads as "no notes".
    pub selected: Option<NoteView>,
    pub opening: bool,
    pub open_error: Option<String>,
    /// The note whose Delete press is armed: a second press deletes it.
    pub armed_delete: Option<u64>,
}

fn notes_store() -> &'static Mutex<HeldNotes> {
    static HELD: OnceLock<Mutex<HeldNotes>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HeldNotes::default()))
}

/// The held notes state, for the native page, the web view and the boot
/// payload.
pub(crate) fn notes_snapshot() -> HeldNotes {
    notes_store()
        .lock()
        .map(|held| held.clone())
        .unwrap_or_default()
}

/// Replace the held notes state with what a read or a press just produced.
pub(crate) fn notes_cache(held: HeldNotes) {
    if let Ok(mut store) = notes_store().lock() {
        *store = held;
    }
}

/// The directory a test pointed this module at, so connector tests never write
/// into the developer's own notebook.
#[cfg(test)]
static NOTES_TEST_DIR: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

#[cfg(test)]
fn notes_dir_for_test() -> Option<std::path::PathBuf> {
    NOTES_TEST_DIR.lock().ok().and_then(|dir| dir.clone())
}

/// Point the connector at a scratch store for the rest of this test binary.
#[cfg(test)]
pub(crate) fn use_temp_notes_dir_for_test(dir: &std::path::Path) {
    if let Ok(mut slot) = NOTES_TEST_DIR.lock() {
        *slot = Some(dir.to_path_buf());
    }
}

fn notes_store_dir() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Some(dir) = notes_dir_for_test() {
        return Some(dir);
    }
    muse_notes::default_store_dir()
}

/// Open the app's own notes file. Every action opens, acts and drops the
/// handle, so the store is a transaction and nothing stale is held.
fn open_notes_store() -> Result<muse_notes::NoteStore, String> {
    let Some(dir) = notes_store_dir() else {
        return Err("there is no home directory to keep notes in".to_owned());
    };
    muse_notes::NoteStore::open(&dir).map_err(|error| error.to_string())
}

/// The listing rows a store answers with.
fn note_rows(store: &muse_notes::NoteStore) -> Vec<NoteRow> {
    store
        .list()
        .into_iter()
        .map(|note| NoteRow {
            id: note.id,
            title: note.title,
            preview: note_preview(&store.get(note.id).map(|n| n.body).unwrap_or_default()),
            updated: utc_label(note.updated_unix_secs as i64, false),
            chars: note.chars,
        })
        .collect()
}

/// The first non-empty line of a body, bounded, for the list.
fn note_preview(body: &str) -> String {
    let line = body
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let line = line.trim();
    if line.chars().count() <= 80 {
        return line.to_owned();
    }
    let mut short: String = line.chars().take(79).collect();
    short.push('…');
    short
}

fn note_view(note: muse_notes::Note) -> NoteView {
    NoteView {
        id: note.id,
        title: note.title,
        body: note.body,
        updated: utc_label(note.updated_unix_secs as i64, false),
    }
}

/// Read the notes file. Blocking: call it on a worker.
pub(crate) fn read_notes() -> HeldNotes {
    let mut held = notes_snapshot();
    held.busy = false;
    held.loaded = true;
    held.error = None;
    // A re-read is a repaint: a pending Delete press is no longer armed.
    held.armed_delete = None;
    held.rows.clear();
    match open_notes_store() {
        Ok(store) => held.rows = note_rows(&store),
        Err(error) => held.error = Some(error),
    }
    notes_cache(held.clone());
    held
}

/// Open one note. Blocking (disk): call it on a worker.
pub(crate) fn open_note(id: u64) -> HeldNotes {
    let mut held = notes_snapshot();
    held.opening = false;
    held.open_error = None;
    held.armed_delete = None;
    if id == 0 {
        held.selected = None;
        held.open_error = Some("That note id is not one this page accepts.".to_owned());
        notes_cache(held.clone());
        return held;
    }
    match open_notes_store() {
        Ok(store) => match store.get(id) {
            Ok(note) => {
                held.selected = Some(note_view(note));
                held.rows = note_rows(&store);
            }
            Err(error) => {
                held.selected = None;
                held.open_error = Some(error.to_string());
            }
        },
        Err(error) => {
            // A store that cannot be opened is the listing's failure too: the
            // detail pane must not be the only place it shows, and stale rows
            // must not keep reading as the notebook.
            held.selected = None;
            held.loaded = true;
            held.error = Some(error.clone());
            held.open_error = Some(error);
            held.rows.clear();
        }
    }
    notes_cache(held.clone());
    held
}

/// Write a new note. The fields are validated by the crate itself, so the
/// page's refusals and the store's cannot disagree.
pub(crate) fn create_note(title: &str, body: &str) -> HeldNotes {
    let mut held = notes_snapshot();
    held.busy = false;
    held.loaded = true;
    match open_notes_store() {
        Ok(mut store) => match store.create(title, body) {
            Ok(note) => {
                held.error = None;
                held.open_error = None;
                // The saved note is the selection; an arm on an older note
                // does not survive it.
                held.armed_delete = None;
                held.selected = Some(note_view(note));
                held.rows = note_rows(&store);
            }
            Err(error) => held.error = Some(error.to_string()),
        },
        Err(error) => held.error = Some(error),
    }
    notes_cache(held.clone());
    held
}

/// Replace a note's title and body.
pub(crate) fn edit_note(id: u64, title: &str, body: &str) -> HeldNotes {
    let mut held = notes_snapshot();
    held.busy = false;
    held.loaded = true;
    match open_notes_store() {
        Ok(mut store) => match store.edit(id, title, body) {
            Ok(note) => {
                held.error = None;
                held.open_error = None;
                held.armed_delete = None;
                held.selected = Some(note_view(note));
                held.rows = note_rows(&store);
            }
            Err(error) => held.open_error = Some(error.to_string()),
        },
        Err(error) => held.error = Some(error),
    }
    notes_cache(held.clone());
    held
}

/// Put the editor back to a new note: nothing is selected, so the next save
/// writes a new note instead of replacing one.
pub(crate) fn clear_note_selection() -> HeldNotes {
    let mut held = notes_snapshot();
    held.selected = None;
    held.open_error = None;
    held.armed_delete = None;
    notes_cache(held.clone());
    held
}

/// Arm one note's Delete. No disk work: the next press on the same note does
/// the delete, and any other press re-arms rather than destroying anything.
pub(crate) fn arm_note_delete(id: u64) -> HeldNotes {
    let mut held = notes_snapshot();
    held.armed_delete = Some(id);
    notes_cache(held.clone());
    held
}

/// Delete the armed note. A different id is refused, so a stray press cannot
/// remove a note nobody armed.
pub(crate) fn delete_note(id: u64) -> HeldNotes {
    let mut held = notes_snapshot();
    held.busy = false;
    if held.armed_delete != Some(id) {
        held.open_error = Some("Deleting a note takes a second press on the same note.".to_owned());
        notes_cache(held.clone());
        return held;
    }
    match open_notes_store() {
        Ok(mut store) => match store.delete(id) {
            Ok(()) => {
                held.error = None;
                held.open_error = None;
                held.armed_delete = None;
                held.selected = None;
                held.rows = note_rows(&store);
            }
            Err(error) => held.open_error = Some(error.to_string()),
        },
        Err(error) => held.error = Some(error),
    }
    notes_cache(held.clone());
    held
}

/// The notes page's one sentence, shared by both windows.
pub(crate) fn notes_sentence(held: &HeldNotes) -> String {
    if held.busy {
        return "Reading your notes…".to_owned();
    }
    if let Some(error) = &held.error {
        return format!("The notes page could not read your notes: {error}");
    }
    if !held.loaded {
        return "No notes read yet.".to_owned();
    }
    if held.rows.is_empty() {
        return "No notes yet. Type a title and a body to write the first one.".to_owned();
    }
    let mut line = format!("{} note(s).", held.rows.len());
    if let Some(id) = held.armed_delete {
        line.push_str(&format!(
            " Delete on note {id} is armed: press Delete again to remove it."
        ));
    }
    line
}

/// The detail pane's own sentence: reading, the store's failure, the selected
/// note, or nothing.
pub(crate) fn note_detail_sentence(held: &HeldNotes) -> String {
    if held.opening {
        return "Reading the note…".to_owned();
    }
    if let Some(error) = &held.open_error {
        return format!("The note could not be opened: {error}");
    }
    match &held.selected {
        Some(note) => format!(
            "Editing “{}” (note {}, updated {}).",
            note.title, note.id, note.updated
        ),
        None => "No note is open. Write one above, or choose a note from the list.".to_owned(),
    }
}

// -- contacts ---------------------------------------------------------------

/// Address books listed per read. Bounded like the agenda's calendar cap.
const MAX_CONTACT_BOOKS: usize = 20;
/// Rows the contacts page paints at most.
const MAX_CONTACT_ROWS: usize = 200;

/// One contact as the list shows it: the card's own name, first address and
/// organization, plus the href that opens it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ContactRow {
    pub name: String,
    pub email: String,
    pub organization: String,
    pub href: String,
}

/// One contact's real fields, as the card carried them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ContactCard {
    pub href: String,
    pub uid: String,
    pub name: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub organization: String,
    pub title: String,
    pub note: String,
}

/// One address book the service named: the page says which book it read from.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ContactsBook {
    pub name: String,
    pub path: String,
}

/// A card staged in memory, before any request exists.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ContactStage {
    pub name: String,
    pub email: String,
    pub phone: String,
    pub book: String,
    /// The exact address book path the approving `PUT` will target, so the page
    /// previews the destination rather than only its name.
    pub book_path: String,
}

/// An edit staged in memory: which card, and the two fields it will rewrite.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ContactEditStage {
    pub href: String,
    pub name: String,
    pub organization: String,
}

/// The contacts page's state. No field holds a password.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldContacts {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub path: String,
    pub linked: bool,
    pub books: Vec<ContactsBook>,
    pub rows: Vec<ContactRow>,
    pub unread: u64,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// The opened card, kept apart from `error` (the listing read) so a failed
    /// detail never reads as "no contacts".
    pub detail: Option<ContactCard>,
    pub opening: bool,
    pub open_error: Option<String>,
    /// The book the picker holds; the staged card is created there.
    pub selected: String,
    pub staged: Option<Box<ContactStage>>,
    pub added: Option<String>,
    /// A staging press's refusal, kept apart from `error` (the books read).
    pub stage_error: Option<String>,
    /// An add press's refusal, kept apart from both.
    pub add_error: Option<String>,
    /// An edit staged in memory, before approval.
    pub staged_edit: Option<Box<ContactEditStage>>,
    /// The href an accepted edit wrote, and its own refusal kept apart.
    pub edited: Option<String>,
    pub edit_error: Option<String>,
}

/// Credentials for one contacts session, kept apart from the paintable state.
struct ContactsSecret {
    account: muse_contacts::ContactsAccount,
    password: String,
    books: Vec<muse_contacts::AddressBook>,
    /// The card staged by [`stage_contact`], before approval.
    pending: Option<muse_contacts::PendingCreate>,
    /// The edit staged by [`stage_contact_edit`], before approval.
    pending_edit: Option<muse_contacts::PendingEdit>,
    /// The one client this session stages and approves with: a staged draft
    /// lives in its client's own queue, so approval must reach that client.
    client: Arc<muse_contacts::ContactsClient>,
}

fn contacts_secret() -> &'static Mutex<Option<ContactsSecret>> {
    static SECRET: OnceLock<Mutex<Option<ContactsSecret>>> = OnceLock::new();
    SECRET.get_or_init(|| Mutex::new(None))
}

fn contacts_store() -> &'static Mutex<HeldContacts> {
    static HELD: OnceLock<Mutex<HeldContacts>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HeldContacts::default()))
}

/// The held contacts state, for the native page, the web view and the boot
/// payload. It carries no secret.
pub(crate) fn contacts_snapshot() -> HeldContacts {
    contacts_store()
        .lock()
        .map(|held| held.clone())
        .unwrap_or_default()
}

/// Replace the held contacts state with what a read or a press produced.
pub(crate) fn contacts_cache(held: HeldContacts) {
    if let Ok(mut store) = contacts_store().lock() {
        *store = held;
    }
}

/// Whether a password is held for this contacts session right now.
pub(crate) fn contacts_linked() -> bool {
    contacts_secret()
        .lock()
        .map(|secret| secret.is_some())
        .unwrap_or(false)
}

/// Link an address-book server for this session: validate the sheet, keep the
/// password in memory only, and drop anything the previous link held. No
/// request is made.
pub(crate) fn link_contacts(
    host: &str,
    port: &str,
    username: &str,
    path: &str,
    password: &str,
) -> Result<HeldContacts, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("Type the contacts server's host first.".to_owned());
    }
    if host.chars().any(|c| c.is_whitespace() || c == '\0') || host.len() > 253 {
        return Err("The host is one server name, without spaces.".to_owned());
    }
    let port = parse_port(port, 443)?;
    let username = username.trim();
    if username.is_empty() {
        return Err("Type the contacts account's user name first.".to_owned());
    }
    if username.contains('\0') || username.len() > 253 {
        return Err("That user name is longer than this page accepts.".to_owned());
    }
    let path = if path.trim().is_empty() {
        "/".to_owned()
    } else {
        path.trim().to_owned()
    };
    if !path.starts_with('/') || path.contains('\0') || path.len() > 512 {
        return Err("The base path is an absolute path like /remote.php/dav/.".to_owned());
    }
    if password.is_empty() {
        return Err("Type the password for this account.".to_owned());
    }
    if password.len() > 1024 {
        return Err("That password is longer than this page accepts.".to_owned());
    }
    let account = muse_contacts::ContactsAccount {
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        base_path: path.clone(),
    };
    if let Ok(mut secret) = contacts_secret().lock() {
        if let Some(mut old) = secret.take() {
            // A re-link drops any staged card: its approving PUT must not land
            // in the book of a session that no longer exists.
            if let Some(pending) = old.pending.take() {
                old.client.deny_create(&pending);
            }
            if let Some(edit) = old.pending_edit.take() {
                old.client.deny_edit(&edit);
            }
            wipe(&mut old.password);
        }
        *secret = Some(ContactsSecret {
            account,
            password: password.to_owned(),
            books: Vec::new(),
            pending: None,
            pending_edit: None,
            client: Arc::new(muse_contacts::ContactsClient::new()),
        });
    }
    let held = HeldContacts {
        host: host.to_owned(),
        port,
        username: username.to_owned(),
        path,
        linked: true,
        ..HeldContacts::default()
    };
    contacts_cache(held.clone());
    Ok(held)
}

/// Forget the contacts credentials and everything read with them.
pub(crate) fn forget_contacts() -> HeldContacts {
    if let Ok(mut secret) = contacts_secret().lock()
        && let Some(mut old) = secret.take()
    {
        if let Some(pending) = old.pending.take() {
            old.client.deny_create(&pending);
        }
        if let Some(edit) = old.pending_edit.take() {
            old.client.deny_edit(&edit);
        }
        wipe(&mut old.password);
    }
    let held = HeldContacts::default();
    contacts_cache(held.clone());
    held
}

/// Read the address books, then every contact in each of them (bounded).
/// Blocking: call it on a worker, never on the app's loop.
pub(crate) fn read_contacts() -> HeldContacts {
    let Some((account, password)) = contacts_secret().lock().ok().and_then(|secret| {
        secret
            .as_ref()
            .map(|secret| (secret.account.clone(), secret.password.clone()))
    }) else {
        let mut held = contacts_snapshot();
        held.busy = false;
        held.loaded = true;
        held.error = Some(
            "Link an address book first: this page keeps no credentials of its own.".to_owned(),
        );
        return held;
    };
    let client = muse_contacts::ContactsClient::new();
    let mut held = contacts_snapshot();
    held.linked = true;
    held.busy = false;
    held.loaded = true;
    held.rows.clear();
    held.unread = 0;
    held.books.clear();
    match client.address_books(&account, &password) {
        Ok(books) => {
            held.books = books
                .iter()
                .take(MAX_CONTACT_BOOKS)
                .map(|book| ContactsBook {
                    name: book.name.clone(),
                    path: book.path.clone(),
                })
                .collect();
            if let Ok(mut secret) = contacts_secret().lock()
                && let Some(secret) = secret.as_mut()
            {
                secret.books = books.clone();
            }
            let mut read = 0u64;
            let mut first_error: Option<String> = None;
            for book in books.iter().take(MAX_CONTACT_BOOKS) {
                match client.contacts(&account, &password, &book.path) {
                    Ok(contacts) => {
                        read += 1;
                        for contact in contacts {
                            if held.rows.len() >= MAX_CONTACT_ROWS {
                                break;
                            }
                            held.rows.push(ContactRow {
                                name: contact.name,
                                email: contact.email,
                                organization: contact.organization,
                                href: contact.id,
                            });
                        }
                    }
                    Err(failure) => {
                        held.unread += 1;
                        first_error.get_or_insert_with(|| failure.to_string());
                    }
                }
            }
            held.rows.sort_by_key(|row| row.name.to_lowercase());
            held.rows.dedup_by(|a, b| a.href == b.href);
            held.error = if read == 0 && !books.is_empty() {
                first_error
            } else {
                None
            };
        }
        Err(failure) => {
            held.error = Some(failure.to_string());
        }
    }
    contacts_cache(held.clone());
    held
}

/// Fetch one contact's card through the crate. Blocking: call it on a worker.
/// The href must be one the listing named, so the page cannot ask for an
/// address outside the discovered books.
pub(crate) fn open_contact(href: &str) -> HeldContacts {
    let mut held = contacts_snapshot();
    let href = href.trim();
    if href.is_empty() || !href.starts_with('/') || href.contains("..") || href.len() > 1024 {
        held.opening = false;
        held.detail = None;
        held.open_error = Some("That contact address is not one this page accepts.".to_owned());
        contacts_cache(held.clone());
        return held;
    }
    let Some((account, password, book_path)) = contacts_secret().lock().ok().and_then(|secret| {
        let secret = secret.as_ref()?;
        let book = secret.books.iter().find(|book| {
            let base = book.path.trim_end_matches('/');
            href == base || href.starts_with(&format!("{base}/"))
        })?;
        Some((
            secret.account.clone(),
            secret.password.clone(),
            book.path.clone(),
        ))
    }) else {
        held.opening = false;
        held.detail = None;
        // Two different refusals: no session at all, or a session whose
        // discovery never named this address.
        held.open_error = Some(if contacts_linked() {
            "That contact is not in an address book this account named.".to_owned()
        } else {
            "Link an address book first: this page keeps no credentials of its own.".to_owned()
        });
        contacts_cache(held.clone());
        return held;
    };
    let client = muse_contacts::ContactsClient::new();
    match client.contact_detail(&account, &password, &book_path, href) {
        Ok(card) => {
            held.opening = false;
            held.open_error = None;
            held.detail = Some(ContactCard {
                href: card.href,
                uid: card.uid,
                name: card.name,
                emails: card.emails,
                phones: card.phones,
                organization: card.organization,
                title: card.title,
                note: card.note,
            });
        }
        Err(failure) => {
            held.opening = false;
            held.detail = None;
            held.open_error = Some(failure.to_string());
        }
    }
    contacts_cache(held.clone());
    held
}

/// Stage one card creation in memory. The crate validates and builds the exact
/// vCard bytes; nothing is sent until [`add_contact`] approves them.
pub(crate) fn stage_contact(
    given: &str,
    family: &str,
    email: &str,
    phone: &str,
    book: &str,
) -> Result<HeldContacts, String> {
    // Credentials first, exactly as the read and the link do: a page that
    // keeps no credentials of its own cannot stage anything.
    if !contacts_linked() {
        return Err(
            "Link an address book first: this page keeps no credentials of its own.".to_owned(),
        );
    }
    let given = given.trim();
    let family = family.trim();
    let email = email.trim();
    let phone = phone.trim();
    let name = format!("{} {}", given, family)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        return Err("Type the contact's name first.".to_owned());
    }
    if name.chars().count() > 200 {
        return Err("That name is longer than 200 characters.".to_owned());
    }
    for (label, value) in [("email", email), ("phone", phone)] {
        if value.chars().count() > 256 {
            return Err(format!("That {label} is longer than 256 characters."));
        }
        if value.contains('\0') {
            return Err("That field carries a control character.".to_owned());
        }
    }
    let mut locked = contacts_secret()
        .lock()
        .map_err(|_| "The contacts session is unavailable.".to_owned())?;
    let secret = locked.as_mut().ok_or_else(|| {
        "Link an address book first: this page keeps no credentials of its own.".to_owned()
    })?;
    if secret.books.is_empty() {
        return Err("Read the address books first: the service names them there.".to_owned());
    }
    // The picker names the target; with no explicit choice, the book already
    // selected, or else the first the service named. A path the service did
    // not name is refused here rather than on the wire.
    let wanted = book.trim().to_owned();
    let current = contacts_snapshot().selected;
    let picked = if wanted.is_empty() {
        secret
            .books
            .iter()
            .find(|entry| entry.path == current)
            .or_else(|| secret.books.first())
    } else {
        match secret.books.iter().find(|entry| entry.path == wanted) {
            Some(entry) => Some(entry),
            None => {
                return Err(
                    "That address book is not one this account named; read the address books again."
                        .to_owned(),
                );
            }
        }
    };
    let Some(picked) = picked else {
        return Err("Read the address books first: the service names them there.".to_owned());
    };
    let book_name = picked.name.clone();
    let book_path = picked.path.clone();
    let draft = muse_contacts::ContactDraft {
        book_path: book_path.clone(),
        given_name: given.to_owned(),
        family_name: family.to_owned(),
        email: email.to_owned(),
        phone: phone.to_owned(),
    };
    let display = draft.display_name();
    let pending = secret
        .client
        .queue_create(draft)
        .map_err(|failure| failure.to_string())?;
    let stage = ContactStage {
        name: display,
        email: email.to_owned(),
        phone: phone.to_owned(),
        book: book_name,
        book_path: book_path.clone(),
    };
    // One staged card at a time: restaging drops the previous handle so an
    // orphaned draft cannot be approved by a later press.
    if let Some(old) = secret.pending.take() {
        secret.client.deny_create(&old);
    }
    secret.pending = Some(pending);
    let mut held = contacts_snapshot();
    held.linked = true;
    held.selected = book_path;
    held.staged = Some(Box::new(stage));
    held.added = None;
    held.stage_error = None;
    held.add_error = None;
    drop(locked);
    contacts_cache(held.clone());
    Ok(held)
}

/// Approve the staged card: exactly one `PUT` of the bytes staged, then the
/// address books read again, because the receipt is not the card being listed.
pub(crate) fn add_contact() -> HeldContacts {
    let mut held = contacts_snapshot();
    let Some((account, password, pending, client)) =
        contacts_secret().lock().ok().and_then(|mut secret| {
            let secret = secret.as_mut()?;
            Some((
                secret.account.clone(),
                secret.password.clone(),
                secret.pending.take()?,
                secret.client.clone(),
            ))
        })
    else {
        // The staged handle is gone, so the preview must not stay pressable:
        // clear it, say why in the press's own field, and cache that.
        held.staged = None;
        held.add_error = Some("Nothing is staged: stage a contact first.".to_owned());
        held.busy = false;
        contacts_cache(held.clone());
        return held;
    };
    match client.approve_create(&account, &password, &pending) {
        Ok(receipt) => {
            held.staged = None;
            held.added = Some(receipt.href);
            held.add_error = None;
        }
        Err(failure) => {
            // The handle was consumed by the attempt, so the draft cannot be
            // approved again: drop the preview and keep the failure's words.
            held.staged = None;
            held.add_error = Some(failure.to_string());
        }
    }
    let mut read = read_contacts();
    // The add's own failure keeps its words, in its own field: the re-read
    // cannot carry them, and a press that failed must not paint as a clean
    // address book or as a failed read.
    read.added = held.added.take();
    read.add_error = held.add_error.take();
    read.staged = None;
    contacts_cache(read.clone());
    read
}

/// Stage one card edit in memory. The crate validates and stages it; nothing is
/// sent until [`edit_contact`] approves it.
pub(crate) fn stage_contact_edit(
    href: &str,
    name: &str,
    organization: &str,
) -> Result<HeldContacts, String> {
    if !contacts_linked() {
        return Err(
            "Link an address book first: this page keeps no credentials of its own.".to_owned(),
        );
    }
    let name = name.trim();
    let organization = organization.trim();
    if name.is_empty() {
        return Err("Type the contact's name first.".to_owned());
    }
    if name.chars().count() > 200 {
        return Err("That name is longer than 200 characters.".to_owned());
    }
    if organization.chars().count() > 200 {
        return Err("That organization is longer than 200 characters.".to_owned());
    }
    if name.contains('\0') || organization.contains('\0') {
        return Err("That field carries a control character.".to_owned());
    }
    let edit = muse_contacts::ContactEdit {
        href: href.trim().to_owned(),
        name: name.to_owned(),
        organization: organization.to_owned(),
    };
    let mut locked = contacts_secret()
        .lock()
        .map_err(|_| "The contacts session is unavailable.".to_owned())?;
    let secret = locked.as_mut().ok_or_else(|| {
        "Link an address book first: this page keeps no credentials of its own.".to_owned()
    })?;
    let pending = secret
        .client
        .queue_edit(edit.clone())
        .map_err(|failure| failure.to_string())?;
    // One staged edit at a time: restaging drops the previous handle so an
    // orphaned edit cannot be approved by a later press.
    if let Some(old) = secret.pending_edit.take() {
        secret.client.deny_edit(&old);
    }
    secret.pending_edit = Some(pending);
    let mut held = contacts_snapshot();
    held.linked = true;
    held.staged_edit = Some(Box::new(ContactEditStage {
        href: edit.href.clone(),
        name: edit.name.clone(),
        organization: edit.organization.clone(),
    }));
    held.edited = None;
    held.edit_error = None;
    drop(locked);
    contacts_cache(held.clone());
    Ok(held)
}

/// Approve the staged edit: exactly one `If-Match` PUT, then the address books
/// read again, because the receipt is not the card being listed.
pub(crate) fn edit_contact() -> HeldContacts {
    let mut held = contacts_snapshot();
    let Some((account, password, pending, client)) =
        contacts_secret().lock().ok().and_then(|mut secret| {
            let secret = secret.as_mut()?;
            Some((
                secret.account.clone(),
                secret.password.clone(),
                secret.pending_edit.take()?,
                secret.client.clone(),
            ))
        })
    else {
        held.staged_edit = None;
        held.edit_error = Some("Nothing is staged: stage an edit first.".to_owned());
        held.busy = false;
        contacts_cache(held.clone());
        return held;
    };
    match client.approve_edit(&account, &password, &pending) {
        Ok(receipt) => {
            held.staged_edit = None;
            held.edited = Some(receipt.href);
            held.edit_error = None;
        }
        Err(failure) => {
            // The handle was consumed by the attempt, so the edit cannot be
            // approved again: drop the preview and keep the failure's words.
            held.staged_edit = None;
            held.edit_error = Some(failure.to_string());
        }
    }
    let mut read = read_contacts();
    read.edited = held.edited.take();
    read.edit_error = held.edit_error.take();
    read.staged_edit = None;
    contacts_cache(read.clone());
    read
}

/// The contacts page's one sentence: what was read, what could not be, or why
/// there is nothing. Both windows print this, so they cannot disagree.
pub(crate) fn contacts_sentence(held: &HeldContacts) -> String {
    if held.busy {
        return "Reading the address books…".to_owned();
    }
    // A press's own refusal, never the read's.
    if let Some(error) = &held.stage_error {
        return format!("The contact could not be staged: {error}");
    }
    if let Some(error) = &held.add_error {
        return format!("The contact could not be added: {error}");
    }
    if let Some(error) = &held.edit_error {
        return format!("The contact could not be edited: {error}");
    }
    if let Some(error) = &held.error {
        return format!("The contacts read did not finish: {error}");
    }
    if !held.linked {
        return "No address book linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down."
            .to_owned();
    }
    let mut line = if !held.loaded {
        format!(
            "Linked to {} as {}. Press Connect to read the address books.",
            held.host, held.username
        )
    } else if held.books.is_empty() {
        "The service named no address books on this account.".to_owned()
    } else if held.rows.is_empty() {
        format!("No contacts in {} address book(s).", held.books.len())
    } else {
        format!(
            "{} contact(s) across {} address book(s).",
            held.rows.len(),
            held.books.len()
        )
    };
    if held.unread > 0 {
        line.push_str(&format!(
            " {} address book(s) could not be read and are not counted.",
            held.unread
        ));
    }
    if let Some(staged) = &held.staged {
        line.push_str(&format!(
            " Staged “{}” in {} ({}). Nothing has been sent yet: press Add contact to approve it.",
            staged.name, staged.book, staged.book_path
        ));
    }
    if held.added.is_some() {
        line.push_str(
            " The service accepted the card; the address books were read again to prove it is listed.",
        );
    }
    if let Some(staged) = &held.staged_edit {
        line.push_str(&format!(
            " Staged an edit of “{}”: the name becomes “{}”, organization “{}”. Nothing has been sent yet: press Save edit to approve it.",
            staged.href,
            staged.name,
            if staged.organization.is_empty() {
                "(none)"
            } else {
                staged.organization.as_str()
            }
        ));
    }
    if held.edited.is_some() {
        line.push_str(" The service accepted the edit; the address books were read again to prove it is listed.");
    }
    line
}

/// The contact pane's one sentence: reading, the crate's failure, or the card.
pub(crate) fn contact_detail_sentence(held: &HeldContacts) -> String {
    if held.opening {
        return "Reading the contact…".to_owned();
    }
    if let Some(error) = &held.open_error {
        return format!("The contact could not be read: {error}");
    }
    match &held.detail {
        Some(card) => format!(
            "{} — {} email(s), {} phone(s).",
            card.name,
            card.emails.len(),
            card.phones.len()
        ),
        None => "No contact is open.".to_owned(),
    }
}

/// Fill the session with the books a read would have discovered, so the
/// detail path can be tested without a server. Test only.
#[cfg(test)]
pub(crate) fn seed_contact_books_for_test(books: &[(&str, &str)]) {
    let found: Vec<muse_contacts::AddressBook> = books
        .iter()
        .map(|(name, path)| muse_contacts::AddressBook {
            name: (*name).to_owned(),
            path: (*path).to_owned(),
        })
        .collect();
    if let Ok(mut secret) = contacts_secret().lock()
        && let Some(secret) = secret.as_mut()
    {
        secret.books = found.clone();
    }
    let mut held = contacts_snapshot();
    held.books = found
        .into_iter()
        .map(|book| ContactsBook {
            name: book.name,
            path: book.path,
        })
        .collect();
    contacts_cache(held);
}

/// The session stores are process-wide, so tests that link, stage or forget
/// take turns rather than racing each other's credentials. The web UI's command
/// tests hold the same guard, because they read and clear the same stores.
/// Fill the session with the calendars a read would have discovered, so the
/// picker and the stage path can be tested without a server. Test only: the
/// real list comes from `CalendarClient::calendars` on a worker.
#[cfg(test)]
pub(crate) fn seed_calendars_for_test(choices: &[(&str, &str)]) {
    let calendars: Vec<muse_calendar::CalendarInfo> = choices
        .iter()
        .map(|(name, path)| muse_calendar::CalendarInfo {
            name: (*name).to_owned(),
            path: (*path).to_owned(),
        })
        .collect();
    if let Ok(mut secret) = calendar_secret().lock()
        && let Some(secret) = secret.as_mut()
    {
        secret.calendars = calendars.clone();
    }
    let mut held = calendar_snapshot();
    held.choices = calendars
        .into_iter()
        .map(|calendar| CalendarChoice {
            name: calendar.name,
            path: calendar.path,
        })
        .collect();
    held.selected = held
        .choices
        .first()
        .map(|choice| choice.path.clone())
        .unwrap_or_default();
    calendar_cache(held);
}

#[cfg(test)]
pub(crate) fn test_guard() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: Mutex<()> = Mutex::new(());
    GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    fn one_at_a_time() -> MutexGuard<'static, ()> {
        test_guard()
    }

    fn link_calendar_for_tests() -> HeldCalendar {
        link_calendar("dav.example.test", "443", "reader", "/dav/", "s3cret-pass")
            .expect("a complete sheet links")
    }

    #[test]
    fn a_typed_utc_instant_round_trips_through_the_pages_own_labels() {
        let _guard = one_at_a_time();
        let epoch = parse_utc("2026-12-01T09:05").expect("a typed instant parses");
        assert_eq!(utc_label(epoch, false), "2026-12-01 09:05 UTC");
        assert_eq!(parse_utc("2026-12-01 09:05"), Some(epoch));
        assert_eq!(utc_label(epoch, true), "2026-12-01 · all day");
        // The epoch is the crate's own count, not a re-interpretation.
        assert_eq!(epoch % 60, 0);
    }

    #[test]
    fn a_time_the_page_cannot_read_is_refused_rather_than_guessed() {
        let _guard = one_at_a_time();
        assert_eq!(parse_utc("tomorrow"), None);
        assert_eq!(parse_utc("2026-13-01T09:00"), None);
        assert_eq!(parse_utc("2026-12-01T24:00"), None);
        assert_eq!(parse_utc("2026-12-01"), None);
        assert_eq!(parse_utc("2026-12-01T09:00:30"), None);
    }

    #[test]
    fn the_sheet_is_validated_before_anything_is_remembered() {
        let _guard = one_at_a_time();
        assert!(link_calendar("", "443", "reader", "/dav/", "pw").is_err());
        assert!(link_calendar("dav.example.test", "0", "reader", "/dav/", "pw").is_err());
        assert!(link_calendar("dav.example.test", "https", "reader", "/dav/", "pw").is_err());
        assert!(link_calendar("dav.example.test", "443", "", "/dav/", "pw").is_err());
        assert!(link_calendar("dav.example.test", "443", "reader", "dav/", "pw").is_err());
        assert!(link_calendar("dav.example.test", "443", "reader", "/dav/", "").is_err());
        assert!(link_mail("", "993", "reader", "pw").is_err());
        assert!(link_mail("imap.example.test", "not-a-port", "reader", "pw").is_err());
        assert!(link_mail("imap.example.test", "993", "reader", "").is_err());
        // A refused sheet leaves the session unlinked.
        forget_calendar();
        forget_mail();
        assert!(!calendar_linked());
        assert!(!mail_linked());
    }

    #[test]
    fn a_password_is_never_part_of_what_a_window_paints() {
        let _guard = one_at_a_time();
        let held = link_calendar_for_tests();
        let painted = serde_json::to_string(&held).expect("the held page serializes");
        assert!(!painted.contains("s3cret-pass"));
        assert!(painted.contains("dav.example.test"));
        assert!(held.linked);
        // Nor is it in the sentence either window prints.
        assert!(!calendar_sentence(&held).contains("s3cret-pass"));
        let mail = link_mail("imap.example.test", "993", "reader", "hunter2").expect("mail links");
        let painted = serde_json::to_string(&mail).expect("the held page serializes");
        assert!(!painted.contains("hunter2"));
        assert!(!mail_sentence(&mail).contains("hunter2"));
        forget_calendar();
        forget_mail();
    }

    #[test]
    fn forgetting_wipes_the_session_and_the_painted_state() {
        let _guard = one_at_a_time();
        link_calendar_for_tests();
        assert!(calendar_linked());
        let held = forget_calendar();
        assert!(!calendar_linked());
        assert!(!held.linked);
        assert!(held.rows.is_empty());
        // The next read is refused in words instead of pretending to read.
        let read = read_calendar_agenda();
        assert!(
            read.error
                .is_some_and(|error| error.contains("Link a calendar first"))
        );
        let forget = forget_mail();
        assert!(!mail_linked());
        assert!(!forget.linked);
    }

    #[test]
    fn staging_before_reading_says_what_to_press_instead_of_failing_quietly() {
        let _guard = one_at_a_time();
        link_calendar_for_tests();
        // Linked, but no calendar path is known yet: discovery names them.
        let refused =
            stage_calendar_event("Standup", "2026-12-01T09:00", "2026-12-01T09:30", "", "")
                .expect_err("the calendar path is not known before a read");
        assert!(refused.contains("Read the agenda first"));
        // And a staged creation is refused before a link exists at all.
        forget_calendar();
        let refused =
            stage_calendar_event("Standup", "2026-12-01T09:00", "2026-12-01T09:30", "", "")
                .expect_err("nothing can be staged without a link");
        assert!(refused.contains("Link a calendar first"));
        forget_mail();
    }

    #[test]
    fn the_picked_calendar_is_the_one_the_draft_targets() {
        let _guard = one_at_a_time();
        link_calendar_for_tests();
        let work = "/dav/calendars/reader/work/";
        let home = "/dav/calendars/reader/home/";
        seed_calendars_for_test(&[("Work", work), ("Home", home)]);
        // The first calendar the service named is the page's starting target.
        assert_eq!(calendar_snapshot().selected, work);
        let held = stage_calendar_event(
            "Planning",
            "2026-12-01T09:00",
            "2026-12-01T09:30",
            "q1",
            home,
        )
        .expect("a draft for the picked calendar stages");
        let staged = held.staged.as_ref().expect("the draft is staged");
        assert_eq!(staged.calendar, "Home");
        assert_eq!(staged.calendar_path, home);
        assert_eq!(held.selected, home);
        // The preview names the destination the approving press will use.
        assert!(calendar_sentence(&held).contains("Staged “Planning” on Home"));
        // Another pick changes the target for the next draft, and only that.
        let held = stage_calendar_event("Review", "2026-12-02T09:00", "2026-12-02T09:30", "", work)
            .expect("the other calendar stages too");
        assert_eq!(
            held.staged.as_ref().map(|stage| stage.calendar.as_str()),
            Some("Work")
        );
        assert_eq!(
            held.staged
                .as_ref()
                .map(|stage| stage.calendar_path.as_str()),
            Some(work)
        );
        // A path the service did not name is refused before it reaches the crate.
        let refused = stage_calendar_event(
            "Nope",
            "2026-12-03T09:00",
            "2026-12-03T09:30",
            "",
            "/dav/calendars/reader/other/",
        )
        .expect_err("an unknown calendar is refused");
        assert!(refused.contains("not one this account named"));
        // The refused draft left the last good target in place.
        assert_eq!(calendar_snapshot().selected, work);
        forget_calendar();
    }

    #[test]
    fn the_contacts_sheet_is_validated_and_an_unlinked_read_says_so() {
        let _guard = one_at_a_time();
        forget_contacts();
        assert!(link_contacts("", "443", "reader", "/dav/", "pw").is_err());
        assert!(link_contacts("dav.example.test", "0", "reader", "/dav/", "pw").is_err());
        assert!(link_contacts("dav.example.test", "https", "reader", "/dav/", "pw").is_err());
        assert!(link_contacts("dav.example.test", "443", "", "/dav/", "pw").is_err());
        assert!(link_contacts("dav.example.test", "443", "reader", "dav/", "pw").is_err());
        assert!(link_contacts("dav.example.test", "443", "reader", "/dav/", "").is_err());
        assert!(!contacts_linked());

        // A read with no session is refused in words, not painted as an empty
        // address book.
        let held = read_contacts();
        assert!(held.rows.is_empty());
        assert!(
            held.error
                .as_deref()
                .is_some_and(|error| error.contains("Link an address book first"))
        );
        assert!(contacts_sentence(&held).contains("did not finish"));

        // A linked session's paintable state carries no password.
        let held = link_contacts("dav.example.test", "443", "reader", "/dav/", "s3cret-pass")
            .expect("a complete sheet links");
        let painted = serde_json::to_string(&held).expect("the held page serializes");
        assert!(!painted.contains("s3cret-pass"));
        assert!(painted.contains("dav.example.test"));
        assert!(!contacts_sentence(&held).contains("s3cret-pass"));
        assert!(contacts_linked());
        forget_contacts();
        assert!(!contacts_linked());
    }

    #[test]
    fn the_contacts_sentences_separate_named_empty_missing_and_open() {
        let unlinked = HeldContacts::default();
        assert!(contacts_sentence(&unlinked).contains("No address book linked yet"));
        let no_books = HeldContacts {
            linked: true,
            loaded: true,
            ..HeldContacts::default()
        };
        assert!(contacts_sentence(&no_books).contains("named no address books"));
        let empty = HeldContacts {
            linked: true,
            loaded: true,
            books: vec![ContactsBook {
                name: "Friends".into(),
                path: "/dav/addressbooks/user/friends/".into(),
            }],
            ..HeldContacts::default()
        };
        assert!(contacts_sentence(&empty).contains("No contacts in 1 address book(s)"));
        let failed = HeldContacts {
            linked: true,
            loaded: true,
            error: Some("the server answered HTTP 500".into()),
            books: empty.books.clone(),
            ..HeldContacts::default()
        };
        assert!(
            contacts_sentence(&failed).contains("did not finish: the server answered HTTP 500")
        );
        assert!(!contacts_sentence(&failed).contains("No contacts in"));
        let partial = HeldContacts {
            linked: true,
            loaded: true,
            unread: 1,
            books: empty.books.clone(),
            rows: vec![ContactRow {
                name: "Ada Lovelace".into(),
                email: "ada@example.test".into(),
                organization: "Analytical Engines".into(),
                href: "/dav/addressbooks/user/friends/ada.vcf".into(),
            }],
            ..HeldContacts::default()
        };
        let line = contacts_sentence(&partial);
        assert!(line.contains("1 contact(s) across 1 address book(s)"));
        assert!(line.contains("1 address book(s) could not be read"));

        // The detail pane is its own surface.
        assert_eq!(
            contact_detail_sentence(&HeldContacts::default()),
            "No contact is open."
        );
        let opening = HeldContacts {
            opening: true,
            ..HeldContacts::default()
        };
        assert_eq!(contact_detail_sentence(&opening), "Reading the contact…");
        let refused = HeldContacts {
            open_error: Some("the server answered HTTP 500".into()),
            ..HeldContacts::default()
        };
        assert!(
            contact_detail_sentence(&refused)
                .contains("The contact could not be read: the server answered HTTP 500")
        );
        let opened = HeldContacts {
            detail: Some(ContactCard {
                href: "/dav/addressbooks/user/friends/ada.vcf".into(),
                uid: "ada-uid".into(),
                name: "Ada Lovelace".into(),
                emails: vec!["ada@example.test".into(), "ada@analytical.test".into()],
                phones: vec!["+44 20 7946 0000".into()],
                organization: "Analytical Engines".into(),
                title: "Mathematician".into(),
                note: "First programmer".into(),
            }),
            ..HeldContacts::default()
        };
        assert_eq!(
            contact_detail_sentence(&opened),
            "Ada Lovelace — 2 email(s), 1 phone(s)."
        );
    }

    #[test]
    fn opening_a_contact_outside_the_named_books_is_refused_in_words() {
        let _guard = one_at_a_time();
        forget_contacts();
        // No session at all.
        let held = open_contact("/dav/addressbooks/user/friends/ada.vcf");
        assert!(held.detail.is_none());
        assert!(
            held.open_error
                .as_deref()
                .is_some_and(|error| error.contains("Link an address book first"))
        );

        link_contacts("dav.example.test", "443", "reader", "/dav/", "pw")
            .expect("a complete sheet links");
        seed_contact_books_for_test(&[("Friends", "/dav/addressbooks/user/friends/")]);
        // A linked session only opens addresses its own discovery named.
        let held = open_contact("/dav/addressbooks/user/other/nope.vcf");
        assert!(held.detail.is_none());
        assert!(
            held.open_error
                .as_deref()
                .is_some_and(|error| error.contains("not in an address book this account named"))
        );
        // A hostile address is refused before anything is sent.
        let held = open_contact("https://elsewhere.test/evil.vcf");
        assert!(
            held.open_error
                .as_deref()
                .is_some_and(|error| error.contains("not one this page accepts"))
        );
        assert!(contact_detail_sentence(&held).contains("could not be read"));
        forget_contacts();
    }

    #[test]
    fn an_unlinked_mailbox_cannot_open_a_message_and_says_why() {
        let _guard = one_at_a_time();
        forget_mail();
        let held = open_mail_message(41);
        assert!(held.body.is_none());
        assert!(
            held.open_error
                .as_deref()
                .is_some_and(|error| error.contains("Link a mailbox first"))
        );
        assert!(mail_body_sentence(&held).contains("could not be read"));
        // The inbox sentence is a different surface: the inbox is not the body.
        assert!(mail_sentence(&held).contains("No mailbox linked yet"));
    }

    #[test]
    fn the_body_sentence_separates_loading_failure_empty_and_open() {
        let opening = HeldMail {
            opening: true,
            ..HeldMail::default()
        };
        assert_eq!(mail_body_sentence(&opening), "Reading the message…");
        let failed = HeldMail {
            open_error: Some("Mail connection timed out".into()),
            ..HeldMail::default()
        };
        assert!(
            mail_body_sentence(&failed)
                .contains("The message could not be read: Mail connection timed out")
        );
        assert_eq!(
            mail_body_sentence(&HeldMail::default()),
            "No message is open."
        );
        // A real body with nothing in it is a read message, not an empty inbox.
        let empty = HeldMail {
            body: Some(MailBody {
                uid: 7,
                subject: "Quiet".into(),
                text: String::new(),
                bytes: 0,
                truncated: false,
                from: "reader@example.test".into(),
            }),
            ..HeldMail::default()
        };
        let line = mail_body_sentence(&empty);
        assert!(line.contains("0 bytes"));
        assert!(!line.contains("inbox is empty"));
        assert!(!mail_sentence(&empty).contains("No message is open"));
    }

    #[test]
    fn a_draft_is_validated_before_it_is_staged() {
        let _guard = one_at_a_time();
        link_mail("imap.example.test", "993", "reader", "pw").expect("mail links");
        assert!(stage_mail("not-an-address", "Subject", "Body").is_err());
        assert!(stage_mail("reader@example.test", "", "Body").is_err());
        assert!(stage_mail("reader@example.test", "Sub\r\nject", "Body").is_err());
        stage_mail("reader@example.test", "Hello", "Body").expect("a valid draft stages");
        let held = mail_snapshot();
        assert_eq!(
            held.staged.as_ref().map(|s| s.to.as_str()),
            Some("reader@example.test")
        );
        assert!(mail_sentence(&held).contains("Nothing has been sent yet"));
        // Approving with no stage is refused in words, in the press's own
        // field: a refused send is not a failed read.
        forget_mail();
        let held = send_mail();
        assert!(
            held.send_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
        assert!(held.error.is_none());
        assert!(mail_sentence(&held).contains("The message could not be sent"));
    }

    #[test]
    fn a_failed_or_missing_draft_is_cleared_so_the_approving_press_cannot_repeat() {
        let _guard = one_at_a_time();
        forget_calendar();
        forget_mail();
        // Nothing staged: the approve path refuses and takes the preview with
        // it, because the handle it would have used does not exist.
        let held = add_calendar_event();
        assert!(
            held.add_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
        assert!(held.staged.is_none());
        assert!(!held.busy);
        // A refused approval is a press failure, never a read failure.
        assert!(held.error.is_none());
        assert!(calendar_sentence(&held).contains("The event could not be added"));
        assert!(!calendar_sentence(&held).contains("read did not finish"));
        // The refusal is what the native page paints, so it must be cached.
        assert!(
            calendar_snapshot()
                .add_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );

        let held = send_mail();
        assert!(
            held.send_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
        assert!(held.staged.is_none());
        assert!(held.error.is_none());
        assert!(mail_sentence(&held).contains("The message could not be sent"));
        assert!(!mail_sentence(&held).contains("read did not finish"));
        assert!(
            mail_snapshot()
                .send_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
    }

    #[test]
    fn a_press_failure_keeps_its_own_sentence_on_all_three_pages() {
        let calendar = HeldCalendar {
            stage_error: Some("Type the event's title first.".into()),
            ..HeldCalendar::default()
        };
        assert_eq!(
            calendar_sentence(&calendar),
            "The event could not be staged: Type the event's title first."
        );
        let calendar = HeldCalendar {
            add_error: Some("authentication failed".into()),
            ..HeldCalendar::default()
        };
        assert!(!calendar_sentence(&calendar).contains("read did not finish"));

        let mail = HeldMail {
            stage_error: Some(
                "Link a mailbox first: this page keeps no credentials of its own.".into(),
            ),
            ..HeldMail::default()
        };
        assert!(mail_sentence(&mail).starts_with("The message could not be staged:"));
        assert!(!mail_sentence(&mail).contains("read did not finish"));
        let mail = HeldMail {
            send_error: Some("authentication failed".into()),
            ..HeldMail::default()
        };
        assert_eq!(
            mail_sentence(&mail),
            "The message could not be sent: authentication failed"
        );

        let contacts = HeldContacts {
            stage_error: Some("Type the contact's name first.".into()),
            ..HeldContacts::default()
        };
        assert_eq!(
            contacts_sentence(&contacts),
            "The contact could not be staged: Type the contact's name first."
        );
        let contacts = HeldContacts {
            add_error: Some("Nothing is staged: stage a contact first.".into()),
            ..HeldContacts::default()
        };
        assert!(!contacts_sentence(&contacts).contains("read did not finish"));

        // A read failure is still the read's sentence: the two never merge.
        let read = HeldContacts {
            error: Some("address book discovery failed: the server answered HTTP 500".into()),
            ..HeldContacts::default()
        };
        assert!(contacts_sentence(&read).starts_with("The contacts read did not finish:"));
    }

    /// The staged draft lives in the client that queued it, so approval must
    /// reach that same client: a fresh one answers "unknown ... contact id" for
    /// a card the page had just previewed, which is what the live seat found.
    #[test]
    fn an_approval_reaches_the_client_that_staged_the_card() {
        let _guard = one_at_a_time();
        forget_contacts();
        // Port 1 on loopback refuses at once, so the press reaches the wire and
        // fails there instead of being looked up in an empty queue.
        link_contacts("127.0.0.1", "1", "reader", "/dav/", "pw").expect("contacts links");
        seed_contact_books_for_test(&[("Friends", "/dav/books/friends/")]);
        let staged =
            stage_contact("Ada", "Lovelace", "ada@example.test", "", "").expect("a card stages");
        assert!(staged.staged.is_some());
        let held = add_contact();
        let error = held.add_error.expect("the approval refused");
        assert!(!error.contains("unknown"), "{error}");
        assert!(
            held.staged.is_none(),
            "the draft is consumed by the attempt"
        );
        forget_contacts();
    }

    /// The same rule for the agenda: the staged event is approved through the
    /// client that staged it.
    #[test]
    fn an_event_approval_reaches_the_client_that_staged_it() {
        let _guard = one_at_a_time();
        forget_calendar();
        link_calendar("127.0.0.1", "1", "reader", "/dav/", "pw").expect("calendar links");
        seed_calendars_for_test(&[("Work", "/dav/calendars/work/")]);
        let staged = stage_calendar_event(
            "Standup",
            "2026-12-01T09:00",
            "2026-12-01T09:30",
            "",
            "/dav/calendars/work/",
        )
        .expect("an event stages");
        assert!(staged.staged.is_some());
        let held = add_calendar_event();
        let error = held.add_error.expect("the approval refused");
        assert!(!error.contains("unknown"), "{error}");
        forget_calendar();
    }

    #[test]
    fn staging_a_contact_guards_in_order_and_previews_the_book_that_will_be_written() {
        let _guard = one_at_a_time();
        forget_contacts();
        // Credentials first: a page that keeps none of its own cannot stage.
        let refused = stage_contact("Ada", "Lovelace", "", "", "")
            .expect_err("nothing stages without a link");
        assert!(refused.contains("Link an address book first"));

        link_contacts("dav.example.test", "443", "reader", "/dav/", "pw")
            .expect("a complete sheet links");
        // Then the fields: a card needs a name before anything else is asked.
        let refused = stage_contact("  ", " ", "", "", "").expect_err("a card needs a name");
        assert!(refused.contains("Type the contact's name first"));
        // Then the books discovery names.
        let refused = stage_contact("Ada", "Lovelace", "", "", "")
            .expect_err("no book is known before a read");
        assert!(refused.contains("Read the address books first"));

        let colleagues = "/dav/addressbooks/user/colleagues/";
        let friends = "/dav/addressbooks/user/friends/";
        seed_contact_books_for_test(&[("Colleagues", colleagues), ("Friends", friends)]);
        // The first book the service named is the page's starting target.
        assert_eq!(contacts_snapshot().selected, "");
        let held = stage_contact("Ada", "Lovelace", "ada@example.test", "+44", "")
            .expect("a complete draft stages without a socket");
        let staged = held.staged.as_ref().expect("the card is staged");
        assert_eq!(staged.name, "Ada Lovelace");
        assert_eq!(staged.book, "Colleagues");
        assert_eq!(staged.book_path, colleagues);
        assert_eq!(held.selected, colleagues);
        assert!(held.error.is_none());
        assert!(held.stage_error.is_none());
        assert!(contacts_sentence(&held).contains("Staged “Ada Lovelace” in Colleagues"));

        // Another pick changes the target, and the staged preview names it.
        let held =
            stage_contact("Grace", "Hopper", "", "", friends).expect("the other book stages too");
        assert_eq!(
            held.staged.as_ref().map(|s| s.book.as_str()),
            Some("Friends")
        );
        assert_eq!(
            held.staged.as_ref().map(|s| s.book_path.as_str()),
            Some(friends)
        );
        // A book the service did not name is refused before it reaches the
        // crate, and the last good target stays in place.
        let refused = stage_contact("Nope", "Nope", "", "", "/dav/addressbooks/user/other/")
            .expect_err("an unknown book is refused");
        assert!(refused.contains("not one this account named"));
        // The refused draft left the last good target in place.
        assert_eq!(contacts_snapshot().selected, friends);
        forget_contacts();
    }

    #[test]
    fn adding_a_contact_with_nothing_staged_is_a_press_failure_in_its_own_words() {
        let _guard = one_at_a_time();
        forget_contacts();
        let held = add_contact();
        assert!(held.staged.is_none());
        assert!(held.added.is_none());
        assert!(
            held.add_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
        assert!(held.error.is_none());
        assert!(contacts_sentence(&held).contains("The contact could not be added"));
        assert!(!contacts_sentence(&held).contains("read did not finish"));
        assert!(
            contacts_snapshot()
                .add_error
                .as_deref()
                .is_some_and(|error| error.contains("Nothing is staged"))
        );
        forget_contacts();
    }

    #[test]
    fn an_unlinked_mailbox_is_refused_in_words_rather_than_read_as_empty() {
        let _guard = one_at_a_time();
        forget_mail();
        let held = read_mail_inbox();
        assert!(held.rows.is_empty());
        assert!(
            held.error
                .as_deref()
                .is_some_and(|error| error.contains("Link a mailbox first"))
        );
        assert!(held.loaded);
    }

    #[test]
    fn the_sentences_say_what_is_loaded_missing_or_unreadable() {
        let _guard = one_at_a_time();
        let unlinked = HeldCalendar::default();
        assert!(calendar_sentence(&unlinked).contains("No calendar linked yet"));
        assert!(mail_sentence(&HeldMail::default()).contains("No mailbox linked yet"));

        let loaded = HeldCalendar {
            linked: true,
            loaded: true,
            calendars: 2,
            ..HeldCalendar::default()
        };
        assert!(calendar_sentence(&loaded).contains("No events in the next 7 days across 2"));

        // Nothing read is not the same as nothing scheduled.
        let no_calendars = HeldCalendar {
            linked: true,
            loaded: true,
            calendars: 0,
            ..HeldCalendar::default()
        };
        assert!(calendar_sentence(&no_calendars).contains("named no calendars"));

        let calendar_failure = HeldCalendar {
            linked: true,
            loaded: true,
            error: Some("authentication failed".into()),
            ..HeldCalendar::default()
        };
        assert!(
            calendar_sentence(&calendar_failure).contains("did not finish: authentication failed")
        );

        // An unreachable join arrives as the crate's own transport text, and the
        // sentence says the read did not finish rather than reporting an empty
        // week. This is the projection the two windows paint.
        let unreachable = HeldCalendar {
            linked: true,
            loaded: true,
            error: Some(
                "error sending request for url (https://dav.example.test/): connection refused"
                    .into(),
            ),
            ..HeldCalendar::default()
        };
        let line = calendar_sentence(&unreachable);
        assert!(line.contains("did not finish: error sending request for url"));
        assert!(!line.contains("No events in the next"));

        let partial = HeldCalendar {
            linked: true,
            loaded: true,
            calendars: 1,
            unread: 1,
            rows: vec![CalendarRow {
                title: "Standup".into(),
                when: "2026-12-01 09:00 UTC".into(),
                calendar: "Work".into(),
            }],
            ..HeldCalendar::default()
        };
        let line = calendar_sentence(&partial);
        assert!(line.contains("1 event(s)"));
        assert!(line.contains("1 calendar(s) could not be read"));

        let failed = HeldMail {
            linked: true,
            loaded: true,
            error: Some("authentication failed".into()),
            ..HeldMail::default()
        };
        assert!(mail_sentence(&failed).contains("did not finish: authentication failed"));
    }
}
