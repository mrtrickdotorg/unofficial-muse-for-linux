//! Minimal `multistatus` scanner for CardDAV, std only.
//!
//! CardDAV discovery and `addressbook-query` replies are XML; this crate only
//! needs three facts out of them:
//! * the `href` inside `current-user-principal` / `addressbook-home-set`,
//! * per-`response` entries: `href`, `displayname`, whether `resourcetype`
//!   contains an `addressbook` collection, and embedded `address-data`.
//!
//! Anything structurally off fails closed with [`XmlError`]. The scanner
//! mirrors the calendar connector's on purpose: one shape, no XML library.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError(pub String);

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed CardDAV XML: {}", self.0)
    }
}

/// Strip any namespace prefix (`D:href` -> `href`).
fn local(tag: &str) -> &str {
    match tag.rsplit_once(':') {
        Some((_, l)) => l,
        None => tag,
    }
}

/// Decode the five predefined XML entities (+ numeric refs).
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let semi = tail.find(';');
        match semi {
            Some(j) => {
                let ent = &tail[1..j];
                match ent {
                    "amp" => out.push('&'),
                    "lt" => out.push('<'),
                    "gt" => out.push('>'),
                    "quot" => out.push('"'),
                    "apos" => out.push('\''),
                    _ if ent.starts_with('#') => {
                        let n = if let Some(hex) =
                            ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X"))
                        {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            ent[1..].parse::<u32>().ok()
                        };
                        match n.and_then(char::from_u32) {
                            Some(c) => out.push(c),
                            None => out.push_str(&tail[..=j]),
                        }
                    }
                    _ => out.push_str(&tail[..=j]),
                }
                rest = &tail[j + 1..];
            }
            None => {
                out.push_str(tail);
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Split raw XML into `(is_close, local_name, inner_text_between_tags)` tokens.
/// Attributes are ignored; comments/PIs are skipped. Text segments are
/// returned as `(false, "", text)` pseudo-tokens only when non-blank.
fn tokenize(xml: &str) -> Result<Vec<(bool, String, String)>, XmlError> {
    let bad = || XmlError("unparseable markup".into());
    let mut toks = Vec::new();
    let b = xml.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            if xml[i..].starts_with("<!--") {
                let end = xml[i..].find("-->").ok_or_else(bad)? + i + 3;
                i = end;
                continue;
            }
            if xml[i..].starts_with("<?") {
                let end = xml[i..].find("?>").ok_or_else(bad)? + i + 2;
                i = end;
                continue;
            }
            // A CDATA section is character data, not markup: several CardDAV
            // servers carry the vCard there, and treating it as a tag would
            // silently drop the card instead of reading it.
            if xml[i..].starts_with("<![CDATA[") {
                let end = xml[i..].find("]]>").ok_or_else(bad)? + i;
                let text = &xml[i + 9..end];
                if !text.trim().is_empty() {
                    toks.push((false, String::new(), text.to_string()));
                }
                i = end + 3;
                continue;
            }
            let end = xml[i..].find('>').ok_or_else(bad)? + i;
            let mut tag = xml[i + 1..end].trim().to_string();
            let mut close = false;
            if let Some(stripped) = tag.strip_prefix('/') {
                close = true;
                tag = stripped.trim().to_string();
            }
            let self_close = tag.ends_with('/');
            if self_close {
                tag = tag[..tag.len() - 1].trim().to_string();
            }
            let name = tag.split_whitespace().next().unwrap_or("").to_string();
            if name.is_empty() {
                return Err(bad());
            }
            let lname = local(&name).to_string();
            toks.push((close, lname.clone(), String::new()));
            if self_close {
                toks.push((true, lname, String::new()));
            }
            i = end + 1;
        } else {
            let end = xml[i..].find('<').map(|j| i + j).unwrap_or(b.len());
            let text = &xml[i..end];
            if !text.trim().is_empty() {
                toks.push((false, String::new(), text.to_string()));
            }
            i = end;
        }
    }
    Ok(toks)
}

/// Find `<outer><href>value</href></outer>` anywhere in the document.
pub(crate) fn inner_href(xml: &str, outer: &str) -> Result<String, XmlError> {
    let toks = tokenize(xml)?;
    let mut i = 0;
    while i < toks.len() {
        if !toks[i].0 && toks[i].1 == outer {
            let mut j = i + 1;
            let mut depth = 1;
            while j < toks.len() {
                let (close, name, _) = &toks[j];
                if !close && name == outer {
                    depth += 1;
                } else if *close && name == outer {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if !close && name == "href" {
                    if j + 1 < toks.len() && toks[j + 1].1.is_empty() {
                        return Ok(unescape(toks[j + 1].2.trim()));
                    }
                    return Err(XmlError(format!("<{outer}> holds an empty href")));
                }
                j += 1;
            }
            return Err(XmlError(format!("<{outer}> has no href child")));
        }
        i += 1;
    }
    Err(XmlError(format!("<{outer}> not found")))
}

/// One entry of a Depth:1 listing / `addressbook-query` reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub href: String,
    pub displayname: String,
    pub is_addressbook: bool,
    pub address_data: Option<String>,
}

/// Split a multistatus body into per-`response` entries.
pub(crate) fn responses(xml: &str) -> Result<Vec<Response>, XmlError> {
    let toks = tokenize(xml)?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !toks[i].0 && toks[i].1 == "response" {
            let mut depth = 1;
            let mut j = i + 1;
            let mut slice: Vec<(bool, String, String)> = Vec::new();
            while j < toks.len() {
                let (close, name, _) = &toks[j];
                if !close && name == "response" {
                    depth += 1;
                } else if *close && name == "response" {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                slice.push(toks[j].clone());
                j += 1;
            }
            if depth != 0 {
                return Err(XmlError("unterminated response element".into()));
            }
            out.push(build_response(&slice)?);
            i = j + 1;
        } else {
            i += 1;
        }
    }
    Ok(out)
}

/// Text of the first `<name>text</name>` in a token slice.
fn first_text(slice: &[(bool, String, String)], name: &str) -> Option<String> {
    let mut k = 0;
    while k < slice.len() {
        if !slice[k].0 && slice[k].1 == name {
            if k + 1 < slice.len() && slice[k + 1].1.is_empty() {
                return Some(unescape(slice[k + 1].2.trim()));
            }
            return Some(String::new());
        }
        k += 1;
    }
    None
}

fn build_response(slice: &[(bool, String, String)]) -> Result<Response, XmlError> {
    let href = first_text(slice, "href").ok_or_else(|| XmlError("response without href".into()))?;
    if href.is_empty() {
        return Err(XmlError("response with empty href".into()));
    }
    let displayname = first_text(slice, "displayname").unwrap_or_default();
    // resourcetype spans from <resourcetype> to </resourcetype>; an address
    // book collection contains an <...:addressbook/> child.
    let mut is_addressbook = false;
    let mut k = 0;
    while k < slice.len() {
        if !slice[k].0 && slice[k].1 == "resourcetype" {
            let mut m = k + 1;
            let mut depth = 1;
            while m < slice.len() {
                let (close, name, _) = &slice[m];
                if !close && name == "resourcetype" {
                    depth += 1;
                } else if *close && name == "resourcetype" {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if !close && name == "addressbook" {
                    is_addressbook = true;
                }
                m += 1;
            }
            break;
        }
        k += 1;
    }
    let address_data = first_text(slice, "address-data");
    Ok(Response {
        href,
        displayname,
        is_addressbook,
        address_data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_home_set_and_refuses_a_missing_one() {
        let xml = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
            <D:response><D:href>/dav/principal/</D:href><D:propstat><D:prop>
            <C:addressbook-home-set><D:href>/dav/addressbooks/user/</D:href>
            </C:addressbook-home-set></D:prop></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            inner_href(xml, "addressbook-home-set").unwrap(),
            "/dav/addressbooks/user/"
        );
        assert!(inner_href(xml, "calendar-home-set").is_err());
    }

    #[test]
    fn splits_responses_and_flags_address_books() {
        let xml = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
            <D:response><D:href>/h/</D:href><D:propstat><D:prop>
            <D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
            <D:response><D:href>/h/friends/</D:href><D:propstat><D:prop>
            <D:displayname>Friends &amp; Family</D:displayname>
            <D:resourcetype><D:collection/><C:addressbook/></D:resourcetype>
            </D:prop></D:propstat></D:response></D:multistatus>"#;
        let r = responses(xml).unwrap();
        assert_eq!(r.len(), 2);
        assert!(!r[0].is_addressbook);
        assert!(r[1].is_addressbook);
        assert_eq!(r[1].displayname, "Friends & Family");
    }

    #[test]
    fn reads_a_card_that_arrives_in_a_cdata_section() {
        let xml = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
            <D:response><D:href>/h/ada.vcf</D:href><D:propstat><D:prop>
            <C:address-data><![CDATA[BEGIN:VCARD
VERSION:3.0
FN:Ada Lovelace
END:VCARD
]]></C:address-data>
            </D:prop></D:propstat></D:response></D:multistatus>"#;
        let r = responses(xml).unwrap();
        let data = r[0]
            .address_data
            .clone()
            .expect("the card is carried through");
        assert!(data.contains("FN:Ada Lovelace"), "{data}");
        assert!(data.starts_with("BEGIN:VCARD"));
    }

    #[test]
    fn rejects_truncated_xml() {
        assert!(responses("<D:multistatus><D:response>").is_err());
    }
}
