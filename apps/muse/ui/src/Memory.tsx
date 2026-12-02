import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";
import type { MemoryEntryView, MemorySnapshot } from "./types";

/// What an opened passage shows: its body, or the service's own reason it no
/// longer holds that address. The same words the native page prints.
function entryText(entry: MemoryEntryView): string {
  if (entry.found) return entry.text;
  const reason = (entry.reason ?? "").trim();
  return reason
    ? `The service no longer holds that memory: ${reason}`
    : "The service no longer holds that memory.";
}

/// The memory page: a query like Search and a read like it. `memory.search` is
/// the service's own memory search; a hit's row opens its passage through
/// `memory.get`, addressed by the `memory_uri` the hit itself published. Nothing
/// here writes, because the recorded routes hold no memory edit or delete.
export function Memory() {
  const boot = window.__MUSE_BOOT__;
  // `query` and `sentence` together name this page's document: the calendar
  // and mail pages carry a sentence too, and neither has a query.
  const memoryBoot =
    boot && "query" in boot && "sentence" in boot && !("calendars" in boot) && !("inbox" in boot)
      ? boot
      : null;
  const [data, setData] = useState<MemorySnapshot | null>(memoryBoot);
  const [query, setQuery] = useState(memoryBoot ? memoryBoot.query : "");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Opening the page costs nothing on the wire: the native side answers with
  // the query, hits and passage it already holds.
  const loadSnapshot = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      const held = await call<MemorySnapshot>("memory.snapshot");
      setData(held);
      if (held.query) setQuery(held.query);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  // Words with no content are refused here, exactly as the native page refuses
  // them: nothing goes on the wire for a query that cannot be a query.
  const search = useCallback(async () => {
    const words = query.trim();
    if (!words) {
      setHint("Type words to search for first.");
      return;
    }
    setHint(null);
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(await call<MemorySnapshot>("memory.search", 180_000, { query: words }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, [query]);

  const open = useCallback(
    async (memoryUri: string) => {
      if (!channelAvailable() || busy) return;
      setBusy(true);
      try {
        setData(
          await call<MemorySnapshot>("memory.open", 120_000, {
            memory_uri: memoryUri,
          }),
        );
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(false);
      }
    },
    [busy],
  );

  const rows = data?.rows ?? [];
  const entry = data?.entry ?? null;

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Memory</h1>
        <span className="count">{rows.length > 0 ? `${rows.length} hits` : ""}</span>
      </div>

      <form
        className="search-box"
        onSubmit={(event) => {
          event.preventDefault();
          void search();
        }}
      >
        <input
          className="search-input"
          type="search"
          value={query}
          placeholder="Search what the agent remembers"
          aria-label="Search memory"
          onChange={(event) => setQuery(event.target.value)}
        />
        <button className="refresh" type="submit" disabled={busy}>
          {busy ? "Reading…" : "Search memory"}
        </button>
      </form>

      {/* The native page's own sentence: one wording for both windows. */}
      <div className="search-for" aria-live="polite">
        {data?.sentence ?? "No memory search yet."}
      </div>
      {hint && <div className="banner">{hint}</div>}
      {error && <div className="banner">Command failed: {error}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}

      {rows.length === 0 ? (
        <div className="empty">
          {!data?.loaded
            ? "No memory search yet. Type words and press Search memory — reading memory writes nothing."
            : data.searching
              ? "Searching memory…"
              : "No memories matched."}
        </div>
      ) : (
        <div className="rows">
          {rows.map((row) =>
            row.memory_uri ? (
              <button
                key={row.memory_uri}
                type="button"
                className="search-row memory-row"
                title="Open this passage"
                disabled={busy}
                onClick={() => void open(row.memory_uri)}
              >
                <div className="search-words">
                  <h3 className="search-title">{row.text}</h3>
                  {row.source && <p className="search-meta">{row.source}</p>}
                </div>
              </button>
            ) : (
              // A hit with no address cannot be opened, so it is shown
              // unpressed rather than guessing an address for it.
              <div key={`${row.source}-${row.text}`} className="search-row memory-row">
                <div className="search-words">
                  <h3 className="search-title">{row.text}</h3>
                  {row.source && <p className="search-meta">{row.source}</p>}
                </div>
              </div>
            ),
          )}
        </div>
      )}

      {entry && (
        <section className="memory-entry" aria-label="Opened memory">
          {entry.source && <p className="search-meta">{entry.source}</p>}
          <p className="memory-entry-text">{entryText(entry)}</p>
        </section>
      )}

      <div className="foot">
        Web UI slice of the port: a read of the service's own memory search and
        one hit's passage. Nothing here writes, because no memory edit or delete
        route exists.
      </div>
    </div>
  );
}
