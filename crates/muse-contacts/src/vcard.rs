//! Minimal vCard reader and writer: the fields a contacts page shows, and the
//! bytes one approved creation sends, std only.
//!
//! The server hands back whatever the card store holds; this reader is
//! tolerant by design (unknown properties are ignored, a malformed block is
//! skipped) but it never invents a value: a field that is absent stays empty.

use crate::client::ContactDraft;

/// One contact as the wire delivered it. Every string is the card's own text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    pub uid: String,
    pub name: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub organization: String,
    pub title: String,
    pub note: String,
}

/// Render one vCard 3.0 for a staged draft. Every value is escaped per RFC
/// 2426 (backslash, `;`, `,`, and a newline as the literal `\n`), so a typed
/// field can never inject a property of its own.
pub(crate) fn render_contact(uid: &str, draft: &ContactDraft) -> String {
    let mut card = String::new();
    card.push_str("BEGIN:VCARD\r\n");
    card.push_str("VERSION:3.0\r\n");
    card.push_str(&format!("UID:{}\r\n", escape(uid)));
    card.push_str(&format!("FN:{}\r\n", escape(&draft.display_name())));
    card.push_str(&format!(
        "N:{};{};;;\r\n",
        escape(draft.family_name.trim()),
        escape(draft.given_name.trim())
    ));
    if !draft.email.trim().is_empty() {
        card.push_str(&format!(
            "EMAIL;TYPE=INTERNET:{}\r\n",
            escape(draft.email.trim())
        ));
    }
    if !draft.phone.trim().is_empty() {
        card.push_str(&format!(
            "TEL;TYPE=VOICE:{}\r\n",
            escape(draft.phone.trim())
        ));
    }
    card.push_str("END:VCARD\r\n");
    card
}

/// vCard TEXT escaping: backslash, `;` and `,` are escaped, a newline becomes
/// the literal `\n`, and a carriage return is dropped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\u{3b}' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

/// Field caps, so one pathological card cannot grow the page without bound.
const MAX_LIST: usize = 4;
const MAX_FIELD_CHARS: usize = 512;

/// Parse every `BEGIN:VCARD … END:VCARD` block in `text`.
pub(crate) fn parse_cards(text: &str) -> Vec<Card> {
    let mut cards = Vec::new();
    let mut card: Option<Card> = None;
    for line in unfold(text) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("BEGIN:VCARD") {
            card = Some(Card::default());
            continue;
        }
        if upper.starts_with("END:VCARD") {
            if let Some(done) = card.take() {
                cards.push(finish(done));
            }
            continue;
        }
        let Some(entry) = card.as_mut() else {
            continue;
        };
        // Property may carry parameters (`EMAIL;TYPE=INTERNET:…`); the name is
        // before the first `;` or `:`, and the value starts after the first
        // colon that is outside a quoted parameter.
        let Some(colon) = value_colon(trimmed) else {
            continue;
        };
        let name = trimmed[..colon]
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let value = unescape(&trimmed[colon + 1..]);
        match name.as_str() {
            "UID" => set_once(&mut entry.uid, &value),
            "FN" => set_once(&mut entry.name, &value),
            "N" if entry.name.is_empty() => set_once(&mut entry.name, &structured_name(&value)),
            "EMAIL" => push_capped(&mut entry.emails, &value),
            "TEL" => push_capped(&mut entry.phones, &value),
            "ORG" => set_once(&mut entry.organization, &value.replace(';', " · ")),
            "TITLE" => set_once(&mut entry.title, &value),
            "NOTE" => set_once(&mut entry.note, &value),
            _ => {}
        }
    }
    cards
}

/// Join continuation lines (RFC 6350 folding: a leading space or tab).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
                continue;
            }
        }
        out.push(line.to_string());
    }
    out
}

/// Index of the colon that starts a property's value, skipping quoted
/// parameter text (`;TYPE="a:b"`).
fn value_colon(line: &str) -> Option<usize> {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

/// `N:Family;Given;Middle;Prefix;Suffix` as "Given Family".
fn structured_name(value: &str) -> String {
    let parts: Vec<&str> = value.split(';').map(str::trim).collect();
    let family = parts.first().copied().unwrap_or("");
    let given = parts.get(1).copied().unwrap_or("");
    match (given.is_empty(), family.is_empty()) {
        (false, false) => format!("{given} {family}"),
        (false, true) => given.to_string(),
        (true, false) => family.to_string(),
        (true, true) => String::new(),
    }
}

fn set_once(slot: &mut String, value: &str) {
    if slot.is_empty() {
        *slot = cap(value);
    }
}

fn push_capped(list: &mut Vec<String>, value: &str) {
    let value = value.trim();
    if value.is_empty() || list.len() >= MAX_LIST || list.iter().any(|seen| seen == value) {
        return;
    }
    list.push(cap(value));
}

fn cap(value: &str) -> String {
    let value = value.trim();
    if value.chars().count() <= MAX_FIELD_CHARS {
        return value.to_string();
    }
    value.chars().take(MAX_FIELD_CHARS).collect()
}

/// vCard text escaping: `\n`/`\N`, `\,`, `\;`, `\\`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(',') => out.push(','),
            Some(';') => out.push(';'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn finish(mut card: Card) -> Card {
    if card.name.trim().is_empty() {
        card.name = card.emails.first().cloned().unwrap_or_default();
    }
    card
}
