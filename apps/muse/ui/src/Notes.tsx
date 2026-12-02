import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable, failureText } from "./api";
import type { NotesSnapshot } from "./types";

/// The notes page: the app's own file, through `muse-notes` and the bridge.
/// Nothing here is a fixture -- every row, body and failure is what the app
/// answered with.
export function Notes() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<NotesSnapshot | null>(
    boot && "armedDelete" in boot ? boot : null,
  );
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The note read's own loading flag: the pane says it is reading rather than
  // claiming no note is open while the disk read runs.
  const [opening, setOpening] = useState(false);

  const adopt = (reply: NotesSnapshot) => {
    setData(reply);
    if (reply.selected) {
      setTitle(reply.selected.title);
      setBody(reply.selected.body);
    }
  };

  // Opening the page asks the app for its held state and, when nothing has
  // been read in this process yet, starts the worker read itself. The read
  // does not run through `busy`, so a press straight after the page opens is
  // not swallowed by it.
  useEffect(() => {
    let live = true;
    const open = async () => {
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      try {
        const held = await call<NotesSnapshot>("notes.snapshot");
        if (!live) return;
        setData(held);
        setError(null);
        if (!held.loaded) {
          const fresh = await call<NotesSnapshot>("notes.read", 60_000);
          if (live) setData(fresh);
        }
      } catch (failure) {
        if (live) setError(failureText(failure));
      }
    };
    void open();
    return () => {
      live = false;
    };
  }, []);

  const read = useCallback(async () => {
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      adopt(await call<NotesSnapshot>("notes.read", 60_000));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const open = useCallback(
    async (id: number) => {
      if (!channelAvailable() || busy) return;
      setBusy(true);
      setOpening(true);
      try {
        adopt(await call<NotesSnapshot>("notes.open", 30_000, { note: id }));
        setError(null);
        setHint(null);
      } catch (failure) {
        setError(failureText(failure));
      } finally {
        setOpening(false);
        setBusy(false);
      }
    },
    [busy],
  );

  // Saving replaces the selected note, or writes a new one when nothing is
  // selected. The empty title is refused in the app's own words.
  const save = useCallback(async () => {
    if (!title.trim()) {
      setHint("Type the note's title first.");
      return;
    }
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      const selected = data?.selected;
      const reply = selected
        ? await call<NotesSnapshot>("notes.edit", 30_000, {
            note: selected.id,
            title,
            body,
          })
        : await call<NotesSnapshot>("notes.create", 30_000, { title, body });
      adopt(reply);
      setError(null);
      setHint(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [title, body, data, busy]);

  // A new note is the app's own "nothing selected" state: clearing only this
  // form would leave the old note selected, and the next save would replace
  // it instead of writing a new one.
  const startNew = useCallback(async () => {
    setTitle("");
    setBody("");
    setHint(null);
    if (!channelAvailable() || busy) return;
    try {
      setData(await call<NotesSnapshot>("notes.new"));
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    }
  }, [busy]);

  // Deleting takes two presses on the same note: the app arms the first and
  // only the second goes to the store.
  const remove = useCallback(async () => {
    const selected = data?.selected;
    if (!selected) {
      setHint("Choose a note first: there is nothing to delete.");
      return;
    }
    if (!channelAvailable() || busy) return;
    setBusy(true);
    try {
      const reply = await call<NotesSnapshot>("notes.delete", 30_000, {
        note: selected.id,
      });
      setData(reply);
      if (reply.armedDelete === selected.id) {
        setHint("Delete is armed: press Delete again to remove this note.");
      } else {
        setHint(null);
        setTitle("");
        setBody("");
      }
      setError(null);
    } catch (failure) {
      setError(failureText(failure));
    } finally {
      setBusy(false);
    }
  }, [data, busy]);

  const rows = data?.rows ?? [];
  const note = data?.selected ?? null;

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Notes</h1>
        <span className="count">{rows.length > 0 ? `${rows.length} notes` : ""}</span>
      </div>

      {/* The native page's own sentence: one wording for both windows. */}
      <div className="connector-status" aria-live="polite">
        {data?.sentence ?? "No notes read yet."}
      </div>
      <div className="search-box">
        <button className="refresh" type="button" disabled={busy} onClick={() => void read()}>
          {busy ? "Reading…" : "Read again"}
        </button>
      </div>
      {hint && <div className="banner">{hint}</div>}
      {error && <div className="banner">Command failed: {error}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}

      <section className="connector-compose" aria-label="Note editor">
        <input
          className="search-input"
          value={title}
          placeholder="Note title"
          aria-label="Note title"
          onChange={(event) => setTitle(event.target.value)}
        />
        <textarea
          className="note-body-input"
          value={body}
          placeholder="Write the note's body"
          aria-label="Note body"
          rows={8}
          onChange={(event) => setBody(event.target.value)}
        />
        <div className="search-box">
          <button className="refresh" type="button" disabled={busy} onClick={() => void startNew()}>
            New note
          </button>
          <button className="refresh" type="button" disabled={busy} onClick={() => void save()}>
            Save note
          </button>
          <button className="refresh" type="button" disabled={busy} onClick={() => void remove()}>
            Delete
          </button>
        </div>
      </section>

      {rows.length === 0 ? (
        <div className="empty">
          {data?.busy
            ? "Reading your notes…"
            : data?.error
              ? "Nothing to show: the notes read did not answer."
              : !data?.loaded
                ? "No notes read yet."
                : "No notes yet. Write the first one above."}
        </div>
      ) : (
        <div className="rows">
          {rows.map((row) => (
            <button
              key={row.id}
              type="button"
              className="search-row note-row"
              aria-label={`Open ${row.title}`}
              onClick={() => void open(row.id)}
            >
              <div className="search-words">
                <h3 className="search-title">{row.title}</h3>
                <p className="search-meta">
                  {row.updated}
                  {row.preview ? ` · ${row.preview}` : " · empty"}
                </p>
              </div>
            </button>
          ))}
        </div>
      )}

      {/* The selected note's own surface: loading, the app's failure, or the
          fields the store holds. Never the listing's empty state. */}
      <section className="connector-compose" aria-label="Note">
        <div className="connector-status" aria-live="polite">
          {opening ? "Reading the note…" : (data?.detailSentence ?? "No note is open.")}
        </div>
        {data?.openError && <div className="banner">Note not opened: {data.openError}</div>}
        {note && (
          <div className="contact-card">
            <h3 className="search-title">{note.title}</h3>
            <p className="search-meta">note {note.id} · updated {note.updated}</p>
            <p className="search-for">{note.body}</p>
          </div>
        )}
      </section>

      <div className="foot">
        Notes live in this app's own file: no account, no server, no network.
        Edits are written to disk as you save them.
      </div>
    </div>
  );
}
