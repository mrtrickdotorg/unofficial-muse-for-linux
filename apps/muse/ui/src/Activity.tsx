import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";
import type { ActivityEntry, ActivitySnapshot } from "./types";

/// The words one row leads with: the service's own status title, or its title
/// while no status title was sent.
function rowTitle(entry: ActivityEntry): string {
  const status = entry.status_title.trim();
  return status || entry.title;
}

/// One sentence naming what the log holds. Only what the read sent is counted;
/// an unread log, a refusal and an empty one are the sections' own words, so
/// this line never repeats them.
function sentence(data: ActivitySnapshot | null): string | null {
  if (!data || data.note || !data.loaded || data.days.length === 0) return null;
  const entries = data.days.reduce((sum, day) => sum + day.activities.length, 0);
  const days = data.days.length;
  return `${days} day(s) and ${entries} entr${entries === 1 ? "y" : "ies"} read.`;
}

/// The Activity page: the account's own log, read-only. `activity.list` is the
/// service's read, projected by the bridge into days and their entries;
/// nothing here writes, because the recorded routes hold no activity write.
export function Activity() {
  const boot = window.__MUSE_BOOT__;
  // The app may open this page with the log it already holds. An object with
  // `days` is this page's boot payload; every other page's boot is not.
  const bootSnapshot = boot && "days" in boot ? (boot as ActivitySnapshot) : null;
  const [data, setData] = useState<ActivitySnapshot | null>(bootSnapshot);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Opening the page costs nothing on the wire: the native side answers with
  // the log it holds. Refresh asks the app to read the service again.
  const load = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(await call<ActivitySnapshot>("activity.snapshot", 120_000));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const days = data?.days ?? [];
  const line = sentence(data);

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Activity</h1>
        <span className="count">{busy ? "Reading…" : ""}</span>
        <button
          className="refresh"
          type="button"
          disabled={busy}
          onClick={() => void load()}
        >
          {busy ? "Reading…" : "Refresh"}
        </button>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}

      {line && <p className="note">{line}</p>}

      {data && !data.loaded ? (
        <div className="empty">
          {data.note ?? "The app has not read the activity log yet."}
        </div>
      ) : days.length === 0 && data?.loaded ? (
        <div className="empty">Nothing has been logged yet.</div>
      ) : (
        days.map((day) => (
          <div key={day.date}>
            <div className="section">
              {day.date} · {day.count} event(s)
            </div>
            <div className="rows">
              {day.activities.map((entry, index) => (
                <div className="task" key={`${day.date}:${entry.timestamp}:${index}`}>
                  <div>{rowTitle(entry)}</div>
                  <div className="meta">
                    {entry.status}
                    {entry.task_label ? ` · ${entry.task_label}` : ""}
                  </div>
                  {entry.subtitle && <div className="meta">{entry.subtitle}</div>}
                </div>
              ))}
            </div>
          </div>
        ))
      )}

      <div className="foot">
        Read-only here: the log is the service's own record, and the recorded
        routes hold no activity write.
      </div>
    </div>
  );
}
