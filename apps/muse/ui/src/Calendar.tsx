import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable, failureText } from "./api";
import type { CalendarSnapshot } from "./types";

/// The calendar page: the reader's own CalDAV sheet, one read of the agenda the
/// service answers with, and an event creation that is staged in the app's
/// memory before a second press sends it. The sheet's password travels to the
/// app and stays there for the session: it is never sent back, logged, written
/// down or offered to a credential store.
export function Calendar() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<CalendarSnapshot | null>(
    boot && "sentence" in boot && "calendars" in boot ? boot : null,
  );
  const [host, setHost] = useState(data?.host ?? "");
  const [port, setPort] = useState(data?.port ? String(data.port) : "443");
  const [username, setUsername] = useState(data?.username ?? "");
  const [path, setPath] = useState(data?.path || "/");
  const [password, setPassword] = useState("");
  const [title, setTitle] = useState("");
  const [start, setStart] = useState("");
  const [end, setEnd] = useState("");
  const [description, setDescription] = useState("");
  // The picker's target: a path the last read named. It travels into the
  // staged draft, so the approving PUT cannot land in another calendar.
  const [calendar, setCalendar] = useState(data?.selected ?? "");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Opening the page costs nothing on the wire: the app answers with the sheet,
  // agenda and staged draft it already holds.
  const loadSnapshot = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      const held = await call<CalendarSnapshot>("calendar.snapshot");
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

  // A read names the calendars; the page adopts the app's own selection rather
  // than keeping a local guess that could drift from the draft's target.
  useEffect(() => {
    if (data?.selected) setCalendar(data.selected);
  }, [data?.selected]);

  // The sheet is checked here before anything reaches the app, so a blank press
  // is answered in words rather than by a link the crates would refuse.
  const connect = useCallback(async () => {
    if (!host.trim()) {
      setHint("Type the calendar server's host first.");
      return;
    }
    if (!username.trim()) {
      setHint("Type the calendar account's user name first.");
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
        await call<CalendarSnapshot>("calendar.connect", 180_000, {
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

  const forget = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<CalendarSnapshot>("calendar.forget"));
      setPassword("");
      setError(null);
      setHint(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  // Re-reading needs no sheet: the app holds this session's link, and Connect
  // has already spent the password box.
  const read = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<CalendarSnapshot>("calendar.read", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  // Staging is local: the app validates the draft and keeps the exact bytes.
  const stage = useCallback(async () => {
    if (!title.trim()) {
      setHint("Type the event's title first.");
      return;
    }
    if (!start.trim() || !end.trim()) {
      setHint("The start and end are UTC times like 2026-12-01T09:00.");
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
        await call<CalendarSnapshot>("calendar.stage", 60_000, {
          title: title.trim(),
          start: start.trim(),
          end: end.trim(),
          description: description.trim(),
          calendar,
        }),
      );
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [title, start, end, description, calendar]);

  // The approving press: exactly one PUT of the bytes previewed.
  const add = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      setData(await call<CalendarSnapshot>("calendar.add", 180_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const rows = data?.rows ?? [];
  const staged = data?.staged ?? null;
  const choices = data?.choices ?? [];
  const target = calendar || data?.selected || choices[0]?.path || "";

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Calendar</h1>
        <span className="count">{rows.length > 0 ? `${rows.length} events` : ""}</span>
      </div>

      <div className="connector-sheet">
        <input
          className="search-input"
          value={host}
          placeholder="dav.example.com"
          aria-label="CalDAV server"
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
          aria-label="Calendar path"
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
        {data?.sentence ?? "No calendar linked yet."}
      </div>
      {hint && <div className="banner">{hint}</div>}
      {error && <div className="banner">Command failed: {error}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}
      {data?.stageError && (
        <div className="banner">The event could not be staged: {data.stageError}</div>
      )}
      {data?.addError && (
        <div className="banner">The event could not be added: {data.addError}</div>
      )}

      {rows.length === 0 ? (
        <div className="empty">
          {!data?.linked
            ? "No calendar linked yet. Enter the server, account and password — the app keeps them in memory for this session only."
            : data?.error
              ? "Nothing to show: the calendar read did not answer."
              : data?.busy
                ? "Reading the agenda…"
                : "No events in the next seven days."}
        </div>
      ) : (
        <div className="rows">
          {rows.map((row, index) => (
            <div key={`${row.calendar}-${row.when}-${index}`} className="search-row calendar-row">
              <div className="search-words">
                <h3 className="search-title">{row.title}</h3>
                <p className="search-meta">
                  {row.when} · {row.calendar}
                </p>
              </div>
            </div>
          ))}
        </div>
      )}

      <section className="connector-compose" aria-label="New event">
        {/* The target calendar: only what the last read named, so a staged
            draft cannot point at a calendar that does not exist. */}
        <select
          className="search-input"
          aria-label="Calendar"
          value={target}
          disabled={choices.length === 0}
          onChange={(event) => setCalendar(event.target.value)}
        >
          {choices.length === 0 ? (
            <option value="">No calendars read yet</option>
          ) : (
            choices.map((choice) => (
              <option key={choice.path} value={choice.path}>
                {`${choice.name} (${choice.path})`}
              </option>
            ))
          )}
        </select>
        <input
          className="search-input"
          value={title}
          placeholder="Standup"
          aria-label="Event title"
          onChange={(event) => setTitle(event.target.value)}
        />
        <input
          className="search-input"
          value={start}
          placeholder="2026-12-01T09:00"
          aria-label="Starts (UTC)"
          onChange={(event) => setStart(event.target.value)}
        />
        <input
          className="search-input"
          value={end}
          placeholder="2026-12-01T09:30"
          aria-label="Ends (UTC)"
          onChange={(event) => setEnd(event.target.value)}
        />
        <input
          className="search-input"
          value={description}
          placeholder="Description (optional)"
          aria-label="Description"
          onChange={(event) => setDescription(event.target.value)}
        />
        <div className="search-box">
          <button className="refresh" type="button" disabled={busy} onClick={() => void stage()}>
            Stage event
          </button>
          {staged && (
            <button className="refresh" type="button" disabled={busy} onClick={() => void add()}>
              Add to calendar
            </button>
          )}
        </div>
        {staged && (
          <div className="search-for">
            {`Staged: ${staged.title} on ${staged.calendar} (${staged.calendar_path}) at ${staged.when}. Nothing has been sent yet.`}
          </div>
        )}
      </section>

      <div className="foot">
        CalDAV through the app's own connector crate: reads, and creation staged
        locally then approved. The credentials live in the app's memory for this
        session and are never written down.
      </div>
    </div>
  );
}
