//! Offline integration tests for muse-contacts.
//!
//! A scripted fake CardDAV server speaks real HTTP over a 127.0.0.1 TCP
//! socket, the same harness shape the calendar connector uses. No internet,
//! no real credentials. The client under test is wired to
//! [`muse_contacts::LoopbackTransport`]; the production TLS transport is never
//! used here.

use muse_contacts::{
    AddressBook, ContactDetail, ContactsAccount, ContactsClient, ContactsError, LoopbackTransport,
};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct LoggedRequest {
    method: String,
    path: String,
    #[allow(dead_code)]
    headers: HashMap<String, String>,
    #[allow(dead_code)]
    body: Vec<u8>,
}

#[derive(Debug, Clone)]
struct Scripted {
    method: &'static str,
    path: &'static str,
    status: u16,
    body: Vec<u8>,
    headers: Vec<(&'static str, &'static str)>,
}

impl Scripted {
    fn text(method: &'static str, path: &'static str, status: u16, body: &str) -> Self {
        Self {
            method,
            path,
            status,
            body: body.as_bytes().to_vec(),
            headers: Vec::new(),
        }
    }

    /// A response carrying its own headers (an ETag for the edit path).
    fn with_headers(mut self, headers: &[(&'static str, &'static str)]) -> Self {
        self.headers = headers.to_vec();
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        401 => "Unauthorized",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn read_request(stream: &mut TcpStream) -> Option<LoggedRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut head = String::new();
    reader.read_line(&mut head).ok()?;
    if head.trim().is_empty() {
        return None;
    }
    let mut parts = head.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end().to_string();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_lowercase();
            let v = v.trim().to_string();
            if k == "content-length" {
                content_len = v.parse().unwrap_or(0);
            }
            headers.insert(k, v);
        }
    }
    let mut body = vec![0u8; content_len.min(8 * 1024 * 1024)];
    if !body.is_empty() {
        reader.read_exact(&mut body).ok()?;
    }
    Some(LoggedRequest {
        method,
        path,
        headers,
        body,
    })
}

struct Fake {
    addr: SocketAddr,
    log: Arc<Mutex<Vec<LoggedRequest>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Fake {
    fn spawn(scripts: Vec<Scripted>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let log_c = Arc::clone(&log);
        let down_c = Arc::clone(&shutdown);
        let handle = std::thread::spawn(move || {
            listener
                .set_nonblocking(true)
                .expect("nonblocking listener");
            while !down_c.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(s) => s,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                };
                let Some(req) = read_request(&mut stream) else {
                    continue;
                };
                log_c.lock().unwrap().push(req.clone());
                let hit = scripts.iter().find(|s| {
                    s.method == req.method
                        && (s.path == req.path
                            || (s.path.ends_with('*')
                                && req.path.starts_with(&s.path[..s.path.len() - 1])))
                });
                match hit {
                    None => {
                        let r = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                        let _ = stream.write_all(r.as_bytes());
                    }
                    Some(s) => {
                        let mut extra = String::new();
                        for (name, value) in &s.headers {
                            extra.push_str(&format!("{name}: {value}\r\n"));
                        }
                        let head = format!(
                            "HTTP/1.1 {} {}\r\ncontent-type: application/xml\r\ncontent-length: {}\r\n{}connection: close\r\n\r\n",
                            s.status,
                            reason(s.status),
                            s.body.len(),
                            extra
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&s.body);
                    }
                }
            }
        });
        Self {
            addr,
            log,
            shutdown,
            handle: Some(handle),
        }
    }

    fn logged(&self) -> Vec<LoggedRequest> {
        self.log.lock().unwrap().clone()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn account(fake: &Fake) -> ContactsAccount {
    ContactsAccount {
        host: "127.0.0.1".to_string(),
        port: fake.addr.port(),
        username: "user".to_string(),
        base_path: "/dav/".to_string(),
    }
}

fn client() -> ContactsClient {
    ContactsClient::with_transport(Arc::new(LoopbackTransport::new()))
}

const PRINCIPAL_XML: &str = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href>
<D:propstat><D:prop><D:current-user-principal><D:href>/dav/principal/</D:href>
</D:current-user-principal></D:prop></D:propstat></D:response></D:multistatus>"#;

const HOMESET_XML: &str = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
<D:response><D:href>/dav/principal/</D:href><D:propstat><D:prop>
<C:addressbook-home-set><D:href>/dav/addressbooks/user/</D:href>
</C:addressbook-home-set></D:prop></D:propstat></D:response></D:multistatus>"#;

const LIST_XML: &str = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
<D:response><D:href>/dav/addressbooks/user/</D:href>
<D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
</D:propstat></D:response>
<D:response><D:href>/dav/addressbooks/user/colleagues/</D:href>
<D:propstat><D:prop><D:displayname>Colleagues</D:displayname>
<D:resourcetype><D:collection/><C:addressbook/></D:resourcetype></D:prop>
</D:propstat></D:response>
<D:response><D:href>/dav/addressbooks/user/friends/</D:href>
<D:propstat><D:prop><D:displayname>Friends</D:displayname>
<D:resourcetype><D:collection/><C:addressbook/></D:resourcetype></D:prop>
</D:propstat></D:response>
</D:multistatus>"#;

const COLLEAGUES: &str = "/dav/addressbooks/user/colleagues/";
const FRIENDS: &str = "/dav/addressbooks/user/friends/";

fn discovery_scripts() -> Vec<Scripted> {
    vec![
        Scripted::text("PROPFIND", "/dav/", 207, PRINCIPAL_XML),
        Scripted::text("PROPFIND", "/dav/principal/", 207, HOMESET_XML),
        Scripted::text("PROPFIND", "/dav/addressbooks/user/", 207, LIST_XML),
    ]
}

fn vcard(uid: &str, name: &str, email: &str) -> String {
    format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\nFN:{name}\r\nEMAIL;TYPE=INTERNET:{email}\r\nEND:VCARD\r\n"
    )
}

fn report_xml(items: &[(&str, String)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:carddav\">",
    );
    for (href, data) in items {
        out.push_str(&format!(
            "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:getetag>\"1\"</D:getetag>\
             <C:address-data>{data}</C:address-data></D:prop></D:propstat></D:response>"
        ));
    }
    out.push_str("</D:multistatus>");
    out
}

const EMPTY_REPORT: &str = r#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"></D:multistatus>"#;

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn discovery_names_both_address_books() {
    let fake = Fake::spawn(discovery_scripts());
    let books = client().address_books(&account(&fake), "pw").unwrap();
    assert_eq!(books.len(), 2);
    assert_eq!(
        books[0],
        AddressBook {
            path: COLLEAGUES.into(),
            name: "Colleagues".into()
        }
    );
    assert_eq!(
        books[1],
        AddressBook {
            path: FRIENDS.into(),
            name: "Friends".into()
        }
    );
    // The home-set collection itself is not a book, and the walk is bounded.
    assert!(!books
        .iter()
        .any(|book| book.path == "/dav/addressbooks/user/"));
    let log = fake.logged();
    assert!(log.iter().all(|r| r.method == "PROPFIND"));
}

#[test]
fn lists_contacts_across_two_address_books() {
    let mut scripts = discovery_scripts();
    scripts.push(Scripted::text(
        "REPORT",
        COLLEAGUES,
        207,
        &report_xml(&[(
            "/dav/addressbooks/user/colleagues/ada.vcf",
            vcard("ada-uid", "Ada Lovelace", "ada@example.test"),
        )]),
    ));
    scripts.push(Scripted::text(
        "REPORT",
        FRIENDS,
        207,
        &report_xml(&[(
            "/dav/addressbooks/user/friends/grace.vcf",
            vcard("grace-uid", "Grace Hopper", "grace@example.test"),
        )]),
    ));
    let fake = Fake::spawn(scripts);
    let c = client();
    let account = account(&fake);
    let books = c.address_books(&account, "pw").unwrap();

    let mut listed = Vec::new();
    for book in &books {
        for contact in c.contacts(&account, "pw", &book.path).unwrap() {
            listed.push((book.name.clone(), contact));
        }
    }

    assert_eq!(listed.len(), 2, "one contact from each book");
    assert_eq!(listed[0].0, "Colleagues");
    assert_eq!(listed[0].1.name, "Ada Lovelace");
    assert_eq!(listed[0].1.email, "ada@example.test");
    assert_eq!(listed[0].1.id, "/dav/addressbooks/user/colleagues/ada.vcf");
    assert_eq!(listed[1].0, "Friends");
    assert_eq!(listed[1].1.name, "Grace Hopper");
    assert_eq!(listed[1].1.email, "grace@example.test");

    // Reads only: the client never wrote anything to the fake.
    let log = fake.logged();
    assert!(log
        .iter()
        .all(|r| r.method == "PROPFIND" || r.method == "REPORT"));
    assert!(log
        .iter()
        .any(|r| r.method == "REPORT" && r.path == COLLEAGUES));
    assert!(log
        .iter()
        .any(|r| r.method == "REPORT" && r.path == FRIENDS));
}

#[test]
fn a_failed_book_is_an_error_not_an_empty_list() {
    let fake = Fake::spawn(vec![Scripted::text("REPORT", COLLEAGUES, 500, "")]);
    let error = client()
        .contacts(&account(&fake), "pw", COLLEAGUES)
        .expect_err("a 500 is a failure, not an empty book");
    assert_eq!(error, ContactsError::Http(500));
    assert!(error.to_string().contains("HTTP 500"));
    assert!(!error.to_string().contains("pw"));
}

#[test]
fn auth_failure_reports_no_password() {
    let fake = Fake::spawn(vec![Scripted::text("REPORT", COLLEAGUES, 401, "")]);
    let error = client()
        .contacts(&account(&fake), "hunter2", COLLEAGUES)
        .expect_err("a 401 is a failure");
    assert_eq!(error, ContactsError::Auth);
    assert!(!error.to_string().contains("hunter2"));
    assert!(!format!("{error:?}").contains("hunter2"));
}

#[test]
fn an_empty_address_book_is_not_a_failure() {
    let fake = Fake::spawn(vec![Scripted::text("REPORT", FRIENDS, 207, EMPTY_REPORT)]);
    let contacts = client()
        .contacts(&account(&fake), "pw", FRIENDS)
        .expect("an empty book reads successfully");
    assert!(contacts.is_empty());
}

#[test]
fn detail_returns_the_cards_own_fields() {
    let card = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:ada-uid\r\nFN:Ada Lovelace\r\n\
                N:Lovelace;Ada;;;\r\nEMAIL;TYPE=INTERNET:ada@example.test\r\n\
                EMAIL;TYPE=WORK:ada@analytical.test\r\nTEL;TYPE=CELL:+44 20 7946 0000\r\n\
                ORG:Analytical Engines;Research\r\nTITLE:Mathematician\r\n\
                NOTE:First programmer\\, arguably.\r\nEND:VCARD\r\n";
    let fake = Fake::spawn(vec![Scripted::text(
        "GET",
        "/dav/addressbooks/user/colleagues/ada.vcf",
        200,
        card,
    )]);
    let detail: ContactDetail = client()
        .contact_detail(
            &account(&fake),
            "pw",
            COLLEAGUES,
            "/dav/addressbooks/user/colleagues/ada.vcf",
        )
        .unwrap();
    assert_eq!(detail.uid, "ada-uid");
    assert_eq!(detail.name, "Ada Lovelace");
    assert_eq!(
        detail.emails,
        vec!["ada@example.test", "ada@analytical.test"]
    );
    assert_eq!(detail.phones, vec!["+44 20 7946 0000"]);
    assert_eq!(detail.organization, "Analytical Engines · Research");
    assert_eq!(detail.title, "Mathematician");
    assert_eq!(detail.note, "First programmer, arguably.");
    assert_eq!(detail.href, "/dav/addressbooks/user/colleagues/ada.vcf");
}

#[test]
fn a_href_outside_the_book_is_refused_without_network() {
    let fake = Fake::spawn(vec![]);
    let error = client()
        .contact_detail(
            &account(&fake),
            "pw",
            COLLEAGUES,
            "/dav/addressbooks/user/friends/grace.vcf",
        )
        .expect_err("a href outside the book cannot be fetched");
    assert!(matches!(error, ContactsError::InvalidArgument(_)));
    assert!(fake.logged().is_empty(), "no request may be sent");
}

// ---------------------------------------------------------------------------
// Approval-gated create: nothing on the wire until approve, one PUT of the
// staged bytes, If-None-Match so no card is ever overwritten, replays dead.
// ---------------------------------------------------------------------------

fn contact_draft(book: &str) -> muse_contacts::ContactDraft {
    muse_contacts::ContactDraft {
        book_path: book.to_string(),
        given_name: "Ada".to_string(),
        family_name: "Lovelace".to_string(),
        email: "ada@example.test".to_string(),
        phone: "+44 20 7946 0000".to_string(),
    }
}

fn put_script(status: u16) -> Vec<Scripted> {
    vec![Scripted {
        method: "PUT",
        path: "/dav/addressbooks/user/colleagues/*",
        status,
        body: b"".to_vec(),
        headers: Vec::new(),
    }]
}

#[test]
fn a_draft_is_validated_before_it_is_staged() {
    let c = client();
    // No name at all: a card needs one.
    let mut d = contact_draft(COLLEAGUES);
    d.given_name = "  ".to_string();
    d.family_name = String::new();
    assert!(matches!(
        c.queue_create(d).unwrap_err(),
        ContactsError::InvalidDraft(_)
    ));
    // A book path must be absolute.
    let mut d = contact_draft(COLLEAGUES);
    d.book_path = "colleagues/".to_string();
    assert!(matches!(
        c.queue_create(d).unwrap_err(),
        ContactsError::InvalidDraft(_)
    ));
    // A typed field may not smuggle a control character onto the wire.
    let mut d = contact_draft(COLLEAGUES);
    d.email = "ada@example.test\u{7}".to_string();
    assert!(matches!(
        c.queue_create(d).unwrap_err(),
        ContactsError::InvalidDraft(_)
    ));
    // And an oversize field is refused rather than truncated.
    let mut d = contact_draft(COLLEAGUES);
    d.phone = "9".repeat(257);
    assert!(matches!(
        c.queue_create(d).unwrap_err(),
        ContactsError::InvalidDraft(_)
    ));
}

#[test]
fn staging_sends_nothing_and_approval_puts_the_staged_card_once() {
    let fake = Fake::spawn(put_script(201));
    let c = client();
    let pending = c.queue_create(contact_draft(COLLEAGUES)).unwrap();
    assert!(fake.logged().is_empty(), "queueing must not touch network");

    let receipt = c.approve_create(&account(&fake), "pw", &pending).unwrap();
    let puts: Vec<LoggedRequest> = fake
        .logged()
        .into_iter()
        .filter(|r| r.method == "PUT")
        .collect();
    assert_eq!(puts.len(), 1, "exactly one PUT");
    assert_eq!(
        puts[0].headers.get("if-none-match").map(|s| s.as_str()),
        Some("*"),
        "an existing card must never be overwritten"
    );
    assert_eq!(
        puts[0].headers.get("content-type").map(|s| s.as_str()),
        Some("text/vcard; charset=utf-8")
    );
    assert!(puts[0].path.starts_with(COLLEAGUES));
    assert!(puts[0].path.ends_with(".vcf"));
    let sent = String::from_utf8_lossy(&puts[0].body);
    assert!(sent.starts_with("BEGIN:VCARD\r\n"), "PUT carries a vCard");
    assert!(sent.contains("FN:Ada Lovelace\r\n"));
    assert!(sent.contains("N:Lovelace;Ada;;;\r\n"));
    assert!(sent.contains("EMAIL;TYPE=INTERNET:ada@example.test\r\n"));
    assert!(sent.contains("TEL;TYPE=VOICE:+44 20 7946 0000\r\n"));
    assert!(sent.ends_with("END:VCARD\r\n"));
    assert_eq!(receipt.href, puts[0].path);
}

#[test]
fn a_creation_lands_in_the_book_that_was_picked() {
    for picked in [
        "/dav/addressbooks/user/colleagues/",
        "/dav/addressbooks/user/friends/",
    ] {
        let path: &'static str = if picked.contains("colleagues") {
            "/dav/addressbooks/user/colleagues/*"
        } else {
            "/dav/addressbooks/user/friends/*"
        };
        let fake = Fake::spawn(vec![Scripted {
            method: "PUT",
            path,
            status: 201,
            body: b"".to_vec(),
            headers: Vec::new(),
        }]);
        let c = client();
        let pending = c.queue_create(contact_draft(picked)).unwrap();
        let receipt = c.approve_create(&account(&fake), "pw", &pending).unwrap();
        let puts: Vec<LoggedRequest> = fake
            .logged()
            .into_iter()
            .filter(|r| r.method == "PUT")
            .collect();
        assert_eq!(puts.len(), 1);
        assert!(
            puts[0].path.starts_with(picked),
            "picked {picked}, PUT went to {}",
            puts[0].path
        );
        assert!(receipt.href.starts_with(picked));
    }
}

#[test]
fn a_second_approval_is_refused_without_another_put() {
    let fake = Fake::spawn(put_script(201));
    let c = client();
    let pending = c.queue_create(contact_draft(COLLEAGUES)).unwrap();
    c.approve_create(&account(&fake), "pw", &pending).unwrap();
    let error = c
        .approve_create(&account(&fake), "pw", &pending)
        .unwrap_err();
    assert!(matches!(error, ContactsError::UnknownCreate));
    let puts = fake
        .logged()
        .into_iter()
        .filter(|r| r.method == "PUT")
        .count();
    assert_eq!(puts, 1, "a replay sends nothing");
}

#[test]
fn deny_drops_the_draft_without_touching_the_network() {
    let fake = Fake::spawn(put_script(201));
    let c = client();
    let pending = c.queue_create(contact_draft(COLLEAGUES)).unwrap();
    assert!(c.deny_create(&pending));
    assert!(fake.logged().is_empty(), "deny must not touch network");
    assert!(matches!(
        c.approve_create(&account(&fake), "pw", &pending)
            .unwrap_err(),
        ContactsError::UnknownCreate
    ));
}

#[test]
fn the_servers_refusals_keep_their_own_words() {
    let conflict = Fake::spawn(put_script(412));
    let c = client();
    let pending = c.queue_create(contact_draft(COLLEAGUES)).unwrap();
    assert!(matches!(
        c.approve_create(&account(&conflict), "pw", &pending)
            .unwrap_err(),
        ContactsError::Conflict
    ));

    let denied = Fake::spawn(put_script(401));
    let pending = c.queue_create(contact_draft(COLLEAGUES)).unwrap();
    assert!(matches!(
        c.approve_create(&account(&denied), "pw", &pending)
            .unwrap_err(),
        ContactsError::Auth
    ));
}

// ---------------------------------------------------------------------------
// The edit path: one If-Match PUT that rewrites only the name and organization
// ---------------------------------------------------------------------------

const ALICE: &str = "/dav/books/c1/alice.vcf";

fn alice_card() -> &'static str {
    "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:u1\r\nFN:Old Name\r\nN:Old;Name;;;\r\n\
     EMAIL;TYPE=INTERNET:old@example.com\r\nTEL;TYPE=VOICE:+155****0100\r\n\
     ORG:Old Co\r\nNOTE:keep me\r\nX-CUSTOM:keep\r\nEND:VCARD\r\n"
}

fn edit_script(get_status: u16, put_status: u16) -> Vec<Scripted> {
    vec![
        Scripted::text("GET", ALICE, get_status, alice_card()).with_headers(&[("etag", "\"v1\"")]),
        Scripted::text("PUT", ALICE, put_status, "").with_headers(&[("etag", "\"v2\"")]),
    ]
}

#[test]
fn an_edit_puts_if_match_and_preserves_every_other_field() {
    let fake = Fake::spawn(edit_script(200, 204));
    let c = client();
    let pending = c
        .queue_edit(muse_contacts::ContactEdit {
            href: ALICE.to_string(),
            name: "New Name".to_string(),
            organization: "New Co".to_string(),
        })
        .unwrap();
    let receipt = c.approve_edit(&account(&fake), "pw", &pending).unwrap();
    assert_eq!(receipt.href, ALICE);
    assert_eq!(receipt.etag.as_deref(), Some("\"v2\""));

    let logged = fake.logged();
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert_eq!(logged[0].method, "GET");
    let put = &logged[1];
    assert_eq!(put.method, "PUT");
    assert_eq!(
        put.headers.get("if-match").map(String::as_str),
        Some("\"v1\"")
    );
    assert_eq!(
        put.headers.get("content-type").map(String::as_str),
        Some("text/vcard; charset=utf-8")
    );
    let body = String::from_utf8(put.body.clone()).unwrap();
    assert!(body.contains("FN:New Name"), "{body}");
    assert!(body.contains("ORG:New Co"), "{body}");
    assert!(!body.contains("FN:Old Name"), "{body}");
    assert!(!body.contains("ORG:Old Co"), "{body}");
    // Every line this client does not edit survives byte for byte.
    for kept in [
        "N:Old;Name;;;",
        "EMAIL;TYPE=INTERNET:old@example.com",
        "TEL;TYPE=VOICE:+155****0100",
        "NOTE:keep me",
        "X-CUSTOM:keep",
    ] {
        assert!(body.contains(kept), "{kept} missing from {body}");
    }
}

#[test]
fn a_card_that_moved_is_refused_not_overwritten() {
    let fake = Fake::spawn(edit_script(200, 412));
    let c = client();
    let pending = c
        .queue_edit(muse_contacts::ContactEdit {
            href: ALICE.to_string(),
            name: "New Name".to_string(),
            organization: String::new(),
        })
        .unwrap();
    assert!(matches!(
        c.approve_edit(&account(&fake), "pw", &pending).unwrap_err(),
        ContactsError::Changed
    ));
    // The staged handle is spent: a replay is an unknown edit, never a second PUT.
    assert!(matches!(
        c.approve_edit(&account(&fake), "pw", &pending).unwrap_err(),
        ContactsError::UnknownEdit
    ));
    assert_eq!(
        fake.logged().iter().filter(|r| r.method == "PUT").count(),
        1
    );
}

#[test]
fn an_edit_needs_a_name_and_a_clean_path() {
    let c = client();
    for (href, name) in [
        ("", "Name"),
        ("relative.vcf", "Name"),
        ("/dav/../etc/passwd", "Name"),
        (ALICE, "   "),
    ] {
        assert!(matches!(
            c.queue_edit(muse_contacts::ContactEdit {
                href: href.to_string(),
                name: name.to_string(),
                organization: String::new(),
            })
            .unwrap_err(),
            ContactsError::InvalidDraft(_)
        ));
    }
}
