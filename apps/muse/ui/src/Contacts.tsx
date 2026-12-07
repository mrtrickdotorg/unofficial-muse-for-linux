import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable, failureText } from "./api";
import type { ContactsSnapshot } from "./types";

/// The contacts page: CardDAV through the app's own connector crate, with the
/// same session-only sheet as Calendar and Mail. Reads only: nothing on this
/// page writes to the server.
export function Contacts() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<ContactsSnapshot | null>(
    boot && "books" in boot && "sentence" in boot ? boot : null,
  );
  const [host, setHost] = useState(data?.host ?? "");
  const [port, setPort] = useState(data?.port ? String(data.port) : "443");
  const [username, setUsername] = useState(data?.username ?? "");
  const [path, setPath] = useState(data?.path || "/");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The card read's own loading flag: the pane says it is reading rather than
  // claiming no contact is open while the GET is on the wire.
  const [opening, setOpening] = useState(false);
  // The add-contact sheet. Nothing typed here leaves the process until the
  // approving press, and the book is one a read actually named.
  const [given, setGiven] = useState("");
  const [family, setFamily] = useState("");
  const [email, setEmail] = useState("");
  const [phone, setPhone] = useState("");
  const [book, setBook] = useState("");
  // The edit's two fields: prefilled from the opened card, staged locally, and
  // only written by the approving Save edit press.
  const [editName, setEditName] = useState("");
  const [editOrg, setEditOrg] = useState("");

  // Opening the page costs nothing on the wire: the app answers with the
  // sheet, books, rows and opened card it already holds.
  const loadSnapshot = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      const held = await call<ContactsSnapshot>("contacts.snapshot");
      setData(held);
      if (held.host) setHost(held.host);
      if (held.username) setUsername(held.username);
      if (held.path) setPath(held.path);
      if (held.port) setPort(String(held.port));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    }
  }, []);

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  const connect = useCallback(async () => {
    if (!host.trim()) {
      setHint("Type the contacts server's host first.");
      return;
    }
    if (!username.trim()) {
      setHint("Type the contacts account's user name first.");
      return;
    }
    if (!password) {
      setHint("Type the password for this account.");
      return;
    }
    setHint(null);
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(
        await call<ContactsSnapshot>("contacts.connect", 180_000, {
          host: host.trim(),
          port: port.trim(),
          username: username.trim(),
          path: path.trim() || "/",
          password,
        }),
      );
      // The app holds the password for this session; the page does not.
      setPassword("");
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [host, port, username, path, password]);

  const read = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<ContactsSnapshot>("contacts.read", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const forget = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<ContactsSnapshot>("contacts.forget"));
      setPassword("");
      setError(null);
      setHint(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  // Opening a contact is a network read of its card: the crate fetches it, and
  // the page paints those fields or the crate's own failure.
  const open = useCallback(
    async (href: string) => {
      if (!channelAvailable() || busy) return;
      setBusy(true);
      setOpening(true);
      try {
        setData(await call<ContactsSnapshot>("contacts.open", 120_000, { href }));
        setError(null);
      } catch (failure) {
        setError(failureText(failure));
      } finally {
        setOpening(false);
        setBusy(false);
      }
    },
    [busy],
  );

  const rows = data?.rows ?? [];
  const books = data?.books ?? [];
  const card = data?.detail ?? null;
  const staged = data?.staged ?? null;
  const stagedEdit = data?.stagedEdit ?? null;
  const target = book || data?.selected || books[0]?.path || "";

  // The edit sheet follows the opened card: opening another contact replaces
  // the fields rather than carrying the last name forward.
  useEffect(() => {
    setEditName(card?.name ?? "");
    setEditOrg(card?.organization ?? "");
  }, [card?.href, card?.name, card?.organization]);

  // Staging an edit is local: the app validates it and keeps the handle.
  const stageEdit = useCallback(async () => {
    if (!card) return;
    if (!editName.trim()) {
      setHint("Type the contact's name first.");
      return;
    }
    setHint(null);
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(
        await call<ContactsSnapshot>("contacts.edit", 60_000, {
          href: card.href,
          name: editName.trim(),
          organization: editOrg.trim(),
        }),
      );
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [card, editName, editOrg]);

  // The approving press: one If-Match PUT, then the app re-reads the books.
  const saveEdit = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(await call<ContactsSnapshot>("contacts.edit_confirm", 120_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  // Staging is local: the app validates the card and keeps the exact bytes.
  const stage = useCallback(async () => {
    if (!given.trim() && !family.trim()) {
      setHint("Type the contact's name first.");
      return;
    }
    setHint(null);
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(
        await call<ContactsSnapshot>("contacts.stage", 60_000, {
          given: given.trim(),
          family: family.trim(),
          email: email.trim(),
          phone: phone.trim(),
          book: target,
        }),
      );
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [given, family, email, phone, target]);

  // The approving press: exactly one PUT of the card previewed.
  const add = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<ContactsSnapshot>("contacts.add", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Contacts</h1>
        <span className="count">{rows.length > 0 ? `${rows.length} contacts` : ""}</span>
      </div>

      <div className="connector-sheet">
        <input
          className="search-input"
          value={host}
          placeholder="dav.example.com"
          aria-label="CardDAV server"
          onChange={(event) => setHost(event.target.value)}
        />
        <input
          className="search-input"
          value={port}
          placeholder="443"
          aria-label="Port"
          onChange={(event) => setPort(event.target.value)}
        />
        <input
          className="search-input"
          value={username}
          placeholder="you@example.com"
          aria-label="User name"
          onChange={(event) => setUsername(event.target.value)}
        />
        <input
          className="search-input"
          value={path}
          placeholder="/remote.php/dav/"
          aria-label="Base path"
          onChange={(event) => setPath(event.target.value)}
        />
        <input
          className="search-input"
          type="password"
          value={password}
          placeholder="kept in memory for this session"
          aria-label="Password"
          autoComplete="off"
          onChange={(event) => setPassword(event.target.value)}
        />
        <div className="search-box">
          <button className="refresh" type="button" disabled={busy} onClick={() => void connect()}>
            {busy ? "Reading…" : "Connect"}
          </button>
          <button className="refresh" type="button" disabled={busy} onClick={() => void read()}>
            Read again
          </button>
          <button className="refresh" type="button" disabled={busy} onClick={() => void forget()}>
            Forget
          </button>
        </div>
      </div>

      {/* The native page's own sentence: one wording for both windows. */}
      <div className="connector-status" aria-live="polite">
        {data?.sentence ?? "No address book linked yet."}
      </div>
      {hint && <div className="banner">{hint}</div>}
      {error && <div className="banner">Command failed: {error}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}
      {data?.stageError && (
        <div className="banner">The contact could not be staged: {data.stageError}</div>
      )}
      {data?.addError && (
        <div className="banner">The contact could not be added: {data.addError}</div>
      )}

      {rows.length === 0 ? (
        <div className="empty">
          {!data?.linked
            ? "No address book linked yet. Enter the server, account and password — the app keeps them in memory for this session only."
            : data?.error
              ? "Nothing to show: the contacts read did not answer."
              : data?.busy
                ? "Reading the address books…"
                : books.length === 0
                  ? "The service named no address books on this account."
                  : "No contacts in these address books."}
        </div>
      ) : (
        <div className="rows">
          {rows.map((row) => (
            <button
              key={row.href}
              type="button"
              className="search-row contact-row"
              aria-label={`Open ${row.name}`}
              onClick={() => void open(row.href)}
            >
              <div className="search-words">
                <h3 className="search-title">{row.name}</h3>
                <p className="search-meta">
                  {row.organization ? `${row.organization} · ` : ""}
                  {row.email}
                </p>
              </div>
            </button>
          ))}
        </div>
      )}

      {/* The opened card's own surface: loading, the crate's failure, or the
          fields the vCard carried. Never the listing's empty state. */}
      <section className="connector-compose" aria-label="Contact">
        <div className="connector-status" aria-live="polite">
          {opening ? "Reading the contact…" : (data?.detailSentence ?? "No contact is open.")}
        </div>
        {data?.openError && <div className="banner">Contact not opened: {data.openError}</div>}
        {card && (
          <div className="contact-card">
            <h3 className="search-title">{card.name}</h3>
            {card.organization && <p className="search-meta">{card.organization}</p>}
            {card.title && <p className="search-meta">{card.title}</p>}
            {card.emails.map((email) => (
              <p key={`email-${email}`} className="search-meta">
                email: {email}
              </p>
            ))}
            {card.phones.map((phone) => (
              <p key={`phone-${phone}`} className="search-meta">
                phone: {phone}
              </p>
            ))}
            {card.note && <p className="search-for">{card.note}</p>}
            {/* Editing writes only the name and organization; every other
                line on the card is preserved by the crate. */}
            <div className="contact-edit">
              <input
                className="search-input"
                aria-label="Edit name"
                value={editName}
                onChange={(event) => setEditName(event.target.value)}
              />
              <input
                className="search-input"
                aria-label="Edit organization"
                placeholder="Organization"
                value={editOrg}
                onChange={(event) => setEditOrg(event.target.value)}
              />
              <div className="search-box">
                <button
                  className="refresh"
                  type="button"
                  disabled={busy}
                  onClick={() => void stageEdit()}
                >
                  Stage edit
                </button>
                {stagedEdit && (
                  <button
                    className="refresh"
                    type="button"
                    disabled={busy}
                    onClick={() => void saveEdit()}
                  >
                    Save edit
                  </button>
                )}
              </div>
              {stagedEdit && (
                <p className="search-for">
                  {`Staged edit: ${stagedEdit.name}${
                    stagedEdit.organization ? ` · ${stagedEdit.organization}` : ""
                  }. Nothing has been sent yet.`}
                </p>
              )}
              {data?.edited && (
                <p className="search-for">
                  The service accepted the edit; the address books were read again to prove it is
                  listed.
                </p>
              )}
              {data?.editError && (
                <div className="banner">Contact not edited: {data.editError}</div>
              )}
            </div>
          </div>
        )}
      </section>

      {/* The add-contact sheet: the book picker offers only the books a read
          named, and the typed card stays local until Add contact. */}
      <section className="connector-compose" aria-label="New contact">
        <select
          className="search-input"
          aria-label="Address book"
          value={target}
          disabled={books.length === 0}
          onChange={(event) => setBook(event.target.value)}
        >
          {books.length === 0 ? (
            <option value="">No address books read yet</option>
          ) : (
            books.map((entry) => (
              <option key={entry.path} value={entry.path}>
                {`${entry.name} (${entry.path})`}
              </option>
            ))
          )}
        </select>
        <input
          className="search-input"
          value={given}
          placeholder="Ada"
          aria-label="Given name"
          onChange={(event) => setGiven(event.target.value)}
        />
        <input
          className="search-input"
          value={family}
          placeholder="Lovelace"
          aria-label="Family name"
          onChange={(event) => setFamily(event.target.value)}
        />
        <input
          className="search-input"
          value={email}
          placeholder="ada@example.com"
          aria-label="Email"
          onChange={(event) => setEmail(event.target.value)}
        />
        <input
          className="search-input"
          value={phone}
          placeholder="+44 20 7946 0000"
          aria-label="Phone"
          onChange={(event) => setPhone(event.target.value)}
        />
        <div className="search-box">
          <button className="refresh" type="button" disabled={busy} onClick={() => void stage()}>
            Stage contact
          </button>
          {staged && (
            <button className="refresh" type="button" disabled={busy} onClick={() => void add()}>
              Add contact
            </button>
          )}
        </div>
        {staged && (
          <div className="search-for">
            {`Staged: ${staged.name} in ${staged.book} (${staged.book_path}). Nothing has been sent yet.`}
          </div>
        )}
      </section>

      <div className="foot">
        CardDAV through the app's own connector crate: reads, and a card staged
        locally then approved. The credentials live in the app's memory for this
        session and are never written down.
      </div>
    </div>
  );
}
