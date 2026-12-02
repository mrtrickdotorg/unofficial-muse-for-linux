import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";
import type { ConnectorDetail, ConnectorRow, ConnectorsSnapshot } from "./types";

/// One sentence naming what the read holds. An unread list, a refusal and an
/// empty account are the sections' own words, so this line repeats none.
function sentence(data: ConnectorsSnapshot | null): string | null {
  if (!data || data.note || !data.loaded || data.connectors.length === 0) return null;
  const linked = data.connectors.filter((row) => row.state === "connected").length;
  const custom = data.custom.length;
  return `${data.connectors.length} connector(s) read, ${linked} connected${
    custom ? `, ${custom} custom` : ""
  }.`;
}

/// One row's state, with the service's own re-auth warning beside it.
function stateText(row: ConnectorRow): string {
  return row.needs_reauth ? `${row.state} · needs reauth` : row.state;
}

/// The Connectors surface: the account's connector inventory, read-only.
/// `connectors.list` and `custom_connectors.list` are the service's reads,
/// projected by the bridge; a row's own detail adds `connectors.get`,
/// `connectors.connect_info` and `connectors.permissions`. Nothing here links,
/// unlinks or disconnects: those routes' request bodies are unrecorded, so the
/// page offers no write and says so.
export function Connectors() {
  const boot = window.__MUSE_BOOT__;
  const bootSnapshot =
    boot && "connectors" in boot ? (boot as ConnectorsSnapshot) : null;
  const [data, setData] = useState<ConnectorsSnapshot | null>(bootSnapshot);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState("");
  const [detail, setDetail] = useState<ConnectorDetail | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailFor, setDetailFor] = useState<string | null>(null);

  const load = useCallback(async (refresh: boolean) => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      const answer = await call<ConnectorsSnapshot>(
        refresh ? "connectors.refresh" : "connectors.snapshot",
        refresh ? 120_000 : 30_000,
      );
      setData(answer);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void load(false);
  }, [load]);

  // One connector at a time: a second press while a detail is in flight is
  // refused in words rather than queued behind the first.
  const open = async (id: string) => {
    if (!channelAvailable()) {
      setDetailError("The app's command channel is not available in this window.");
      return;
    }
    if (detailFor) {
      setDetailError("One connector detail is already in flight; wait for it to land.");
      return;
    }
    setDetailFor(id);
    setDetailError(null);
    try {
      setDetail(await call<ConnectorDetail>("connector.detail", 30_000, { connector: id }));
    } catch (failure) {
      // A failed detail proves nothing about the list: keep both as they are.
      setDetailError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setDetailFor(null);
    }
  };

  const rows = data?.connectors ?? [];
  const needle = filter.trim().toLowerCase();
  const shown = needle
    ? rows.filter(
        (row) =>
          row.name.toLowerCase().includes(needle) || row.id.toLowerCase().includes(needle),
      )
    : rows;
  const line = sentence(data);

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Connectors</h1>
        <span className="count">
          {busy ? "Reading…" : needle ? `${shown.length} of ${rows.length}` : ""}
        </span>
        <button
          className="refresh"
          type="button"
          disabled={busy}
          onClick={() => void load(true)}
        >
          {busy ? "Reading…" : "Refresh"}
        </button>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}
      {line && <p className="note">{line}</p>}

      <input
        className="search"
        type="search"
        aria-label="Filter connectors"
        placeholder="Filter connectors"
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
      />

      {data && !data.loaded ? (
        <div className="empty">
          {data.note ?? "The app has not read the connectors yet."}
        </div>
      ) : rows.length === 0 && data?.loaded ? (
        <div className="empty">The account names no connectors.</div>
      ) : shown.length === 0 ? (
        <div className="empty">No connector matches that filter.</div>
      ) : (
        <div className="rows">
          {shown.map((row) => (
            <div className="task" key={row.id}>
              <button
                className="inline-button"
                type="button"
                onClick={() => void open(row.id)}
                disabled={detailFor === row.id}
              >
                {row.name}
              </button>
              <div className="meta">
                {stateText(row)}
                {row.management_kind ? ` · ${row.management_kind}` : ""}
                {row.is_custom ? " · custom" : ""}
              </div>
              {row.description && <div className="meta">{row.description}</div>}
              <div className="meta">{row.id}</div>
            </div>
          ))}
        </div>
      )}

      {(data?.custom.length ?? 0) > 0 && (
        <>
          <div className="section">Custom connectors</div>
          <div className="rows">
            {data?.custom.map((custom) => (
              <div className="task" key={custom.name}>
                <div>{custom.name}</div>
                <div className="meta">
                  {custom.hosts.join(", ")}
                  {custom.schema ? ` · ${custom.schema}` : ""}
                  {custom.mode ? ` · ${custom.mode}` : ""}
                  {custom.connected ? " · connected" : ""}
                  {custom.disabled ? " · disabled" : ""}
                </div>
              </div>
            ))}
          </div>
        </>
      )}

      {detailError && <div className="banner">Command failed: {detailError}</div>}

      {detail && (
        <div className="card">
          <div className="section">{detail.connector.name}</div>
          <div className="meta">
            {stateText(detail.connector)}
            {detail.connector.management_kind ? ` · ${detail.connector.management_kind}` : ""}
            {detail.connector.is_custom ? " · custom" : ""}
          </div>
          {detail.connector.description && (
            <div className="meta">{detail.connector.description}</div>
          )}
          {detail.action && (
            <div className="meta">
              Connect action: {detail.action.type}
              {detail.action.url && (
                <>
                  {" — "}
                  <a href={detail.action.url} target="_blank" rel="noreferrer noopener">
                    {detail.action.url}
                  </a>
                </>
              )}
            </div>
          )}
          {detail.sections.map((section, sectionIndex) => (
            <div key={`${section.label}:${sectionIndex}`}>
              {section.label && <div className="meta">{section.label}</div>}
              {section.groups.map((group, groupIndex) => (
                <div key={`${group.label}:${groupIndex}`}>
                  <div className="meta">{group.label}</div>
                  {group.methods.map((method) => (
                    <div className="meta" key={method.key}>
                      {method.label || method.key} · {method.mode}
                    </div>
                  ))}
                </div>
              ))}
            </div>
          ))}
        </div>
      )}

      <div className="foot">
        Read-only here: the account's connector inventory, its connect action and
        its permissions are reads. Linking, unlinking and disconnecting are not
        offered because those routes' request bodies are unrecorded, so nothing
        on this page writes to the account.
      </div>
    </div>
  );
}
