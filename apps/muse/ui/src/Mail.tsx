import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable, failureText } from "./api";
import type { MailSnapshot } from "./types";

/// The mail page: IMAP through the app's own connector crate, with the same
/// session-only sheet as Calendar and the same staged-then-approved send.
export function Mail() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<MailSnapshot | null>(
    boot && "sentence" in boot && "inbox" in boot ? boot : null,
  );
  const [host, setHost] = useState(data?.host ?? "");
  const [port, setPort] = useState(data?.port ? String(data.port) : "993");
  const [username, setUsername] = useState(data?.username ?? "");
  const [password, setPassword] = useState("");
  const [to, setTo] = useState("");
  const [subject, setSubject] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const loadSnapshot = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      const held = await call<MailSnapshot>("mail.snapshot");
      setData(held);
      if (held.host) setHost(held.host);
      if (held.username) setUsername(held.username);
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
      setHint("Type the mail server's host first.");
      return;
    }
    if (!username.trim()) {
      setHint("Type the mail account's user name first.");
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
        await call<MailSnapshot>("mail.connect", 180_000, {
          host: host.trim(),
          port: port.trim(),
          username: username.trim(),
          password,
        }),
      );
      setPassword("");
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [host, port, username, password]);

  const forget = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<MailSnapshot>("mail.forget"));
      setPassword("");
      setError(null);
      setHint(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  // Re-reading the inbox needs no sheet: the app holds this session's link,
  // and Connect has already spent the password box.
  const read = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<MailSnapshot>("mail.refresh", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const stage = useCallback(async () => {
    if (!to.trim()) {
      setHint("Type the recipient's address first.");
      return;
    }
    if (!subject.trim()) {
      setHint("Type the subject first.");
      return;
    }
    if (!body.trim()) {
      setHint("Type the message first.");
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
        await call<MailSnapshot>("mail.stage", 60_000, {
          to: to.trim(),
          subject: subject.trim(),
          body,
        }),
      );
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [to, subject, body]);

  // Opening a message is a network read of its body: the crate fetches the
  // plain text, and the page paints that text or the crate's own failure.
  const open = useCallback(async (uid: number) => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<MailSnapshot>("mail.read", 120_000, { uid }));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const send = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<MailSnapshot>("mail.send", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const rows = data?.rows ?? [];
  const staged = data?.staged ?? null;
  const opened = data?.body ?? null;

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Mail</h1>
        <span className="count">{rows.length > 0 ? `${rows.length} messages` : ""}</span>
      </div>

      <div className="connector-sheet">
        <input
          className="search-input"
          value={host}
          placeholder="imap.example.com"
          aria-label="IMAP server"
          onChange={(event) => setHost(event.target.value)}
        />
        <input
          className="search-input"
          value={port}
          placeholder="993"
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

      <div className="connector-status" aria-live="polite">
        {data?.sentence ?? "No mailbox linked yet."}
      </div>
      {hint && <div className="banner">{hint}</div>}
      {error && <div className="banner">Command failed: {error}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}
      {data?.stageError && (
        <div className="banner">The message could not be staged: {data.stageError}</div>
      )}
      {data?.sendError && (
        <div className="banner">The message could not be sent: {data.sendError}</div>
      )}

      {rows.length === 0 ? (
        <div className="empty">
          {!data?.linked
            ? "No mailbox linked yet. Enter the server, account and password — the app keeps them in memory for this session only."
            : data?.error
              ? "Nothing to show: the mail read did not answer."
              : data?.busy
                ? "Reading the mailbox…"
                : "The inbox is empty."}
        </div>
      ) : (
        <div className="rows">
          {rows.map((row) => (
            <button
              key={row.uid}
              type="button"
              className="search-row mail-row"
              aria-label={`Open ${row.subject}`}
              onClick={() => void open(row.uid)}
            >
              <div className="search-words">
                <h3 className="search-title">{row.subject}</h3>
                <p className="search-meta">
                  {row.from} · {row.date}
                </p>
              </div>
            </button>
          ))}
        </div>
      )}

      {/* The opened message's own surface: loading, the crate's failure, or the
          fetched plain text. Never the inbox's empty state. */}
      <section className="connector-compose" aria-label="Message body">
        <div className="connector-status" aria-live="polite">
          {data?.bodySentence ?? "No message is open."}
        </div>
        {data?.openError && (
          <div className="banner">Message not opened: {data.openError}</div>
        )}
        {opened && <pre className="search-for mail-body-text">{opened.text}</pre>}
      </section>

      <section className="connector-compose" aria-label="New message">
        <input
          className="search-input"
          value={to}
          placeholder="name@example.com"
          aria-label="To"
          onChange={(event) => setTo(event.target.value)}
        />
        <input
          className="search-input"
          value={subject}
          placeholder="Subject"
          aria-label="Subject"
          onChange={(event) => setSubject(event.target.value)}
        />
        <textarea
          className="search-input"
          value={body}
          placeholder="Plain text only"
          aria-label="Message"
          rows={4}
          onChange={(event) => setBody(event.target.value)}
        />
        <div className="search-box">
          <button className="refresh" type="button" disabled={busy} onClick={() => void stage()}>
            Stage message
          </button>
          {staged && (
            <button className="refresh" type="button" disabled={busy} onClick={() => void send()}>
              Send message
            </button>
          )}
        </div>
        {staged && (
          <div className="search-for">
            {`Staged (${staged.bytes} bytes): to ${staged.to} · subject “${staged.subject}”. Nothing has been sent yet.`}
          </div>
        )}
      </section>

      <div className="foot">
        IMAP through the app's own connector crate: headers, and a send staged
        locally then approved. The credentials live in the app's memory for this
        session and are never written down.
      </div>
    </div>
  );
}
