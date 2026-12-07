import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";

/// One capability preset the account's runtime offers (`peers.status`).
type Preset = { id: string; capabilities: string[] };

/// The Connections availability the app reads once per press. It is the only
/// `peers.*` read the client makes: the listing routes answer 503 while the
/// runtime reports the product disabled, so this catalog is what the page can
/// paint without inventing rows.
type PeersStatus = {
  ok: boolean;
  enabled: boolean;
  supported: boolean;
  availability: string;
  allowed_operations: string[];
  features: Record<string, boolean>;
  presets: Preset[];
  invite_presets: string[];
  chat_pairing: boolean;
  invite_open: boolean;
  invite_inbox: boolean;
  invite_decline: boolean;
};

const availabilityWords = (status: PeersStatus): string => {
  if (!status.supported) {
    return "This account's runtime does not carry Connections at all.";
  }
  if (status.enabled) {
    return "Connections are enabled for this account.";
  }
  return "Connections are not enabled for this account yet.";
};

/// The names the runtime itself reports as on; an empty list is said so, never
/// left as a blank section.
const enabledFeatures = (features: Record<string, boolean>): string[] =>
  Object.entries(features)
    .filter(([, on]) => on)
    .map(([name]) => name);

export function Connections() {
  const [data, setData] = useState<PeersStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // One read per press, the same rule the other pages keep: opening the page
  // reads once, and Refresh is the only other read. Nothing here writes.
  const refresh = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      const answer = await call<PeersStatus>("connections.refresh", 40_000);
      setData(answer);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const features = data ? enabledFeatures(data.features) : [];
  const presets = data?.presets ?? [];

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Connections</h1>
        <span className="count">{data ? data.availability : ""}</span>
        <button className="refresh" onClick={() => void refresh()} disabled={busy}>
          {busy ? "Reading…" : "Refresh"}
        </button>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}

      {!data ? (
        <div className="empty">
          {busy
            ? "Reading the account's Connections availability…"
            : "The availability has not been read yet. Press Refresh — nothing here claims the page is empty."}
        </div>
      ) : (
        <>
          <div className="section">{availabilityWords(data)}</div>

          {!data.enabled && (
            <div className="empty">
              The people, invite, request and sharing reads answer 503 while the
              runtime reports this state, so there are no rows to show. Nothing
              here retries or writes on its own.
            </div>
          )}

          <div className="section">What this runtime allows</div>
          {features.length === 0 ? (
            <div className="empty">No feature of Connections is on for this account.</div>
          ) : (
            <div className="rows">
              {features.map((name) => (
                <div key={name} className="goal">
                  <div className="goal-words">
                    <h3>{name}</h3>
                  </div>
                </div>
              ))}
            </div>
          )}

          <div className="section">Capability presets</div>
          {presets.length === 0 ? (
            <div className="empty">The runtime sent no presets.</div>
          ) : (
            <div className="rows">
              {presets.map((preset) => (
                <div key={preset.id} className="goal">
                  <div className="goal-words">
                    <h3>{preset.id}</h3>
                    <p className="goal-body">
                      {preset.capabilities.length === 0
                        ? "No capabilities"
                        : preset.capabilities.join(", ")}
                    </p>
                  </div>
                </div>
              ))}
            </div>
          )}

          <div className="section">Invites</div>
          <div className="empty">
            {data.invite_presets.length === 0
              ? "The runtime named no invite preset."
              : `Invite presets: ${data.invite_presets.join(", ")}.`}
            {data.chat_pairing || data.invite_open || data.invite_inbox || data.invite_decline
              ? " Some invite actions are on; the app has no invite form yet."
              : " Pairing, opening and declining invites are all off."}
          </div>
        </>
      )}
    </div>
  );
}
