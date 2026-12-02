import { useCallback, useEffect, useRef, useState } from "react";
import { call, channelAvailable } from "./api";
import type {
  BillingAnswer,
  SettingsSnapshot,
  SettingsUpdates,
  SettingsVoices,
} from "./types";

/// The app's own sentence, word for word: the native card shows the same
/// string, so the page adds no clause of its own -- not while checking, not
/// when a download is waiting, not ever. The buttons carry what the state
/// offers next.
function updatesSentence(updates: SettingsUpdates): string {
  return (
    updates.status ||
    (updates.appimage
      ? "Updates come from the rolling AppImage release."
      : "This copy updates through its own channel (store or checkout), not here.")
  );
}

function Row({
  label,
  value,
  className,
  hint,
}: {
  label: string;
  value: string;
  className?: string;
  hint?: string;
}) {
  return (
    <div className={className ? `settings-row ${className}` : "settings-row"}>
      <span className="settings-label">{label}</span>
      <span className="settings-value">
        {value}
        {hint && <span className="note"> · {hint}</span>}
      </span>
    </div>
  );
}

function sentence(failure: unknown): string {
  return failure instanceof Error ? failure.message : String(failure);
}

export function Settings() {
  const boot = window.__MUSE_BOOT__;
  const bootData: SettingsSnapshot | null =
    boot && "link" in boot ? boot : null;
  const [data, setData] = useState<SettingsSnapshot | null>(bootData);
  const [error, setError] = useState<string | null>(null);
  // One settings change at a time: the app holds a single ticket for the
  // panel's presses, so every flip control waits while one is in flight --
  // the native panel's own rule, since a second press there is refused.
  const [flipping, setFlipping] = useState<string | null>(null);
  // A connector reset is two presses on the same row: the first arms it and
  // a repaint disarms, which is the native panel's safe default.
  const [armed, setArmed] = useState<string | null>(null);
  const [resetting, setResetting] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  // The updater's own one press at a time: the app holds a single check and a
  // single installer, and refuses a second press while one runs.
  const [updating, setUpdating] = useState<string | null>(null);
  const [updateRefusal, setUpdateRefusal] = useState<string | null>(null);
  // The status the last snapshot carried. A refusal describes the step it was
  // refused in, so once the app's own status moves on the sentence is about a
  // step that ended.
  const updateStatusSeen = useRef<string | null>(null);
  // Sign-out clears the app's saved link and returns this window to its
  // sign-in page: the app repaints the window, so the page only has a refusal
  // to print.
  const [signingOut, setSigningOut] = useState(false);
  const [signOutRefusal, setSignOutRefusal] = useState<string | null>(null);
  // The voice inventory is a read of the app's own route: one press at a time,
  // and the reply is what this page paints -- never a list it made up.
  const [refreshingVoices, setRefreshingVoices] = useState(false);
  const [voiceRefusal, setVoiceRefusal] = useState<string | null>(null);
  // The filter is this window's own work: it narrows the rows the app already
  // sent and asks nothing of the service.
  const [voiceFilter, setVoiceFilter] = useState("");
  // The inventory the app last answered. The boot payload carries one; a press
  // on this page replaces it, so a read of the route never has to rebuild the
  // rest of the surface.
  const [voices, setVoices] = useState<SettingsVoices | null>(
    bootData?.voices ?? null,
  );
  // The wallet is a read of its own: nothing in the boot snapshot carries it,
  // so the page is explicit that it has not read the payment methods yet
  // instead of painting an empty list as if the account had none.
  const [billing, setBilling] = useState<BillingAnswer | null>(null);
  const [readingBilling, setReadingBilling] = useState(false);
  const [billingRefusal, setBillingRefusal] = useState<string | null>(null);

  // Opening the page costs nothing: the native side answers with the state its
  // own paints left behind.
  const loadSnapshot = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      const held = await call<SettingsSnapshot>("settings.snapshot");
      setData(held);
      setVoices(held.voices ?? null);
      setError(null);
      if (
        updateStatusSeen.current !== null &&
        held.updates.status !== updateStatusSeen.current
      ) {
        setUpdateRefusal(null);
      }
      updateStatusSeen.current = held.updates.status;
    } catch (failure) {
      setError(sentence(failure));
    }
  }, []);

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  // An unread policy is not an empty one: the read is the chat panel's, asked
  // for when this page opens, and it lands after the first answer by an amount
  // this page cannot know. The app's own paint says when the projection changed
  // -- it calls this hook -- and only then does the page ask again. No timer,
  // no guessing at how long a read takes, and a policy that changes while the
  // window is open reaches it the same way.
  useEffect(() => {
    window.musePolicyReady = () => {
      void loadSnapshot();
    };
    // The updater's answer lands after the press that asked for it has already
    // answered, and it can be a press from the native card. The app says when
    // it is in, and the page reads again -- no timer, no guessed interval.
    window.museUpdatesReady = () => {
      void loadSnapshot();
    };
    return () => {
      delete window.musePolicyReady;
      delete window.museUpdatesReady;
    };
  }, [loadSnapshot]);

  const policy = data?.policy;
  const connectors = policy?.connectors.join("|") ?? "";
  // A repaint disarms the reset row: the connectors list changing is the paint.
  useEffect(() => {
    setArmed(null);
  }, [connectors]);

  const flip = async (label: string, value: string) => {
    if (flipping || resetting) return;
    setFlipping(label);
    setRefusal(null);
    try {
      // The app's own table decides what the row becomes; the page sends the
      // row it shows, not a word it made up.
      await call("settings.policy.set", 15_000, { label, value });
    } catch (failure) {
      setRefusal(sentence(failure));
    } finally {
      setFlipping(null);
    }
  };

  const reset = async (connector: string) => {
    if (resetting || flipping) return;
    if (armed !== connector) {
      setArmed(connector);
      return;
    }
    setArmed(null);
    setResetting(connector);
    setRefusal(null);
    try {
      await call("settings.connector.reset", 15_000, { connector });
    } catch (failure) {
      setRefusal(sentence(failure));
    } finally {
      setResetting(null);
    }
  };

  const updatePress = async (command: string) => {
    if (updating) return;
    setUpdating(command);
    setUpdateRefusal(null);
    try {
      // The check and the download run in the app, on its own threads; the
      // answer is the state, so the page reads it back either way.
      await call(command, 120_000);
    } catch (failure) {
      setUpdateRefusal(sentence(failure));
    } finally {
      setUpdating(null);
      await loadSnapshot();
    }
  };

  const signOut = async () => {
    if (signingOut) return;
    setSigningOut(true);
    setSignOutRefusal(null);
    try {
      await call("settings.sign_out", 15_000);
    } catch (failure) {
      setSignOutRefusal(sentence(failure));
    } finally {
      setSigningOut(false);
    }
  };

  const refreshVoices = async () => {
    if (refreshingVoices) return;
    setRefreshingVoices(true);
    setVoiceRefusal(null);
    try {
      // The inventory is read by the app, through the route the two settled
      // reads came from; the answer is the whole settings surface again, so the
      // page paints what it was handed and the other sections stay current.
      const held = await call<SettingsSnapshot>("settings.voices", 15_000);
      setData(held);
      setVoices(held.voices ?? null);
    } catch (failure) {
      setVoiceRefusal(sentence(failure));
    } finally {
      setRefreshingVoices(false);
    }
  };

  const readBilling = async () => {
    if (readingBilling) return;
    setReadingBilling(true);
    setBillingRefusal(null);
    try {
      // One read per press, through the app's own wallet route. Changing a
      // plan or a card is not recorded in this client, so nothing here writes.
      const answer = await call<BillingAnswer>("settings.billing", 20_000);
      setBilling(answer);
    } catch (failure) {
      setBillingRefusal(sentence(failure));
    } finally {
      setReadingBilling(false);
    }
  };

  const link = data?.link;
  const updates = data?.updates;
  const needle = voiceFilter.trim().toLowerCase();
  const shownVoices = (voices?.voices ?? []).filter((voice) =>
    needle === ""
      ? true
      : voice.name.toLowerCase().includes(needle) ||
        voice.description.toLowerCase().includes(needle),
  );

  return (
    <div className="page settings-page">
      <div className="top">
        <h1 className="title">Settings</h1>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}

      <h2 className="section">This app</h2>
      {link?.linked ? (
        <div className="linked">
          {/* The native label's own first word, so the two surfaces open the
              section the same way. */}
          <p className="note">Linked.</p>
          <Row label="Interpreter" value={link.interpreter} />
          <Row label="Session folder" value={link.session_folder} />
          <div className="host-actions">
            <button
              type="button"
              className="inline-button danger"
              disabled={signingOut}
              onClick={() => void signOut()}
            >
              {signingOut ? "Signing out…" : "Sign out"}
            </button>
          </div>
          {signOutRefusal && (
            <p className="note write-refusal">{signOutRefusal}</p>
          )}
        </div>
      ) : (
        <p className="note">
          No saved link. The app is on its sign-in surface; signing in there
          rebuilds this window's pages.
        </p>
      )}

      <h2 className="section">Updates</h2>
      <p className="note updates-status">
        {updates
          ? updatesSentence(updates)
          : "The native page has not painted its updates section yet."}
      </p>
      <div className="host-actions">
        {/* No check to offer, so no press drawn -- the native card's rule. A
            press during a check stays possible otherwise: the app refuses it
            with its own sentence and the page shows that. */}
        {updates?.appimage && (
          <button
            type="button"
            className="inline-button"
            disabled={updating !== null}
            onClick={() => void updatePress("update.check")}
          >
            {updating === "update.check" || updates.busy ? "Working…" : updates.check_label}
          </button>
        )}
        {updates?.action_label && (
          <button
            type="button"
            className="inline-button"
            disabled={updating !== null || updates.busy}
            onClick={() => void updatePress("update.install")}
          >
            {updating === "update.install" ? "Working…" : updates.action_label}
          </button>
        )}
      </div>
      {updateRefusal && <p className="note write-refusal">{updateRefusal}</p>}

      <h2 className="section">Policy</h2>
      {policy?.loaded ? (
        <div className="policy-loaded">
          {policy.rows.map((row) =>
            row.flip ? (
              <div className="settings-row policy-row" key={row.label}>
                <span className="settings-label">{row.label}</span>
                <span className="settings-value">
                  {row.value}
                  <button
                    type="button"
                    className="inline-button"
                    disabled={flipping !== null || resetting !== null}
                    onClick={() => void flip(row.label, row.value)}
                  >
                    {flipping === row.label ? "Setting…" : `Set to ${row.flip}`}
                  </button>
                </span>
              </div>
            ) : (
              <Row key={row.label} label={row.label} value={row.value} className="policy-row" />
            ),
          )}
          {policy.connectors.map((name) => (
            <div className="settings-row policy-row" key={`connector-${name}`}>
              <span className="settings-label">{name}</span>
              <span className="settings-value">
                connector grants
                <button
                  type="button"
                  className="inline-button danger"
                  disabled={flipping !== null || resetting !== null}
                  onClick={() => void reset(name)}
                >
                  {resetting === name
                    ? "Resetting…"
                    : armed === name
                      ? "Confirm reset"
                      : "Reset"}
                </button>
              </span>
            </div>
          ))}
          {refusal && <p className="note write-refusal">{refusal}</p>}
          {policy.withheld > 0 && (
            <p className="note">
              {policy.withheld} setting(s) the service withheld.
            </p>
          )}
          {policy.rows.length === 0 && policy.connectors.length === 0 && (
            <p className="note">No policy settings.</p>
          )}
        </div>
      ) : (
        <p className="note">
          {policy?.note ??
            "The chat panel has not read policy settings in this session, so this page is not claiming there are none."}
        </p>
      )}

      <h2 className="section">Voice</h2>
      {voices?.loaded ? (
        <div className="voices-loaded">
          {voices.current && (
            <div className="settings-row voice-current">
              <span className="settings-label">Current voice</span>
              <span className="settings-value">
                {voices.current.voice_name}
                <span className="note">
                  {" "}· {voices.current.source} · {voices.current.voice_id}
                </span>
              </span>
            </div>
          )}
          {voices.current?.sample_line && (
            <p className="note voice-sample">{voices.current.sample_line}</p>
          )}
          {voices.suggested.length > 0 && (
            <div className="voice-suggested">
              <p className="note">Suggested</p>
              {voices.suggested.map((voice) => (
                <Row
                  key={`suggested-${voice.id}`}
                  label={voice.name}
                  value={voice.id}
                  className="voice-suggested-row"
                />
              ))}
            </div>
          )}
          <div className="settings-row voice-filter">
            <label className="settings-label" htmlFor="voice-filter">
              Filter voices
            </label>
            <span className="settings-value">
              <input
                id="voice-filter"
                value={voiceFilter}
                onChange={(event) => setVoiceFilter(event.target.value)}
              />
            </span>
          </div>
          <p className="note voice-count">
            {needle === ""
              ? `${voices.voices.length} voice(s).`
              : `${shownVoices.length} of ${voices.voices.length} voice(s).`}
          </p>
          {shownVoices.map((voice) => (
            <Row
              key={voice.id}
              label={voice.name}
              value={voice.description || voice.id}
              className="voice-row"
              hint={voice.tone || undefined}
            />
          ))}
          <div className="host-actions">
            <button
              type="button"
              className="inline-button"
              disabled={refreshingVoices}
              onClick={() => void refreshVoices()}
            >
              {refreshingVoices ? "Reading…" : "Refresh voices"}
            </button>
          </div>
          {voiceRefusal && (
            <p className="note write-refusal">{voiceRefusal}</p>
          )}
        </div>
      ) : (
        <p className="note">
          {voices?.note ??
            "The app has not read the voice list yet, so this page is not claiming there are none."}
        </p>
      )}

      <h2 className="section">Plan and billing</h2>
      <div className="host-actions">
        <button
          type="button"
          className="inline-button"
          disabled={readingBilling}
          onClick={() => void readBilling()}
        >
          {readingBilling ? "Reading…" : "Read payment methods"}
        </button>
      </div>
      {billingRefusal && (
        <p className="note write-refusal">{billingRefusal}</p>
      )}
      {billing ? (
        <>
          <p className="note">{billing.sentence}</p>
          {billing.payment_methods.map((row) => (
            <Row
              key={`${row.method}-${row.name}`}
              label={row.name || row.method}
              value={row.method}
              hint={row.credentials.join(", ")}
            />
          ))}
        </>
      ) : (
        <p className="note">
          This page has not read the account&apos;s payment methods yet, so it is
          not claiming there are none.
        </p>
      )}

      <div className="foot">
        Web UI slice of the port: rendered from the same link, update state and
        policy the native pages hold. A policy flip, a connector reset and Sign
        out go through the app's own paths; check, download and restart go
        through its own updater. The voice inventory is read-only: this page can
        re-read it and narrow it, but nothing here picks a voice. Plan and
        billing is the wallet's own read; changing a plan or a card has no
        recorded route, so no press here tries.
      </div>
    </div>
  );
}
