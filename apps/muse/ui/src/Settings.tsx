import { useCallback, useEffect, useRef, useState } from "react";
import { call, channelAvailable } from "./api";
import type {
  BillingAnswer,
  ProvidersAnswer,
  ProvidersView,
  SettingsPaneAnswer,
  SettingsSnapshot,
  SettingsUpdates,
  SettingsVoices,
  SettingsVoicesAnswer,
} from "./types";

/// Muse 14.1's Settings panes, in the client's own order. A pane with a
/// command behind it reads its route once on the press that opens it; the
/// four with no command say the service's reason and ask nothing.
type Pane = { slug: string; label: string; command: string | null };

const PANES: Pane[] = [
  { slug: "account", label: "Account", command: "settings.account" },
  { slug: "activity", label: "Activity", command: "settings.activity" },
  { slug: "games", label: "Games", command: "games.host_status" },
  { slug: "general", label: "General", command: null },
  { slug: "identity", label: "Identity", command: "settings.identity" },
  { slug: "media", label: "Media", command: null },
  { slug: "models", label: "Models", command: "settings.models" },
  { slug: "notifications", label: "Notifications", command: null },
  { slug: "privacy", label: "Privacy", command: null },
  { slug: "spaces", label: "Spaces", command: "settings.spaces" },
  { slug: "voice", label: "Voice", command: "settings.voices" },
];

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

/// One route-backed pane's line: the app's projected sentence once the press
/// has answered, and "Not read yet." until it has -- the native page's own
/// starting label, Account included.
function PaneLine({ line }: { line?: string }) {
  return line ? (
    <p className="note pane-line">{line}</p>
  ) : (
    <p className="note">Not read yet.</p>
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
  // a repaint disarms, which the native panel's safe default.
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
  // The panes: one is shown, and the press that shows a route-backed pane is
  // also the press that reads it -- exactly one request, no preload.
  const [pane, setPane] = useState("account");
  const [paneLines, setPaneLines] = useState<Record<string, string>>({});
  const [paneBusy, setPaneBusy] = useState<string | null>(null);
  const [paneRefusal, setPaneRefusal] = useState<string | null>(null);
  // The Freebuff card's answer: the app's own sentence, never wording this
  // page made up. Under the app's test build the press records the choice.
  const [freebuffStatus, setFreebuffStatus] = useState<string | null>(null);
  const [freebuffBusy, setFreebuffBusy] = useState(false);
  // The small handoffs: the extension's page and a pasted invite code. Each
  // press answers with the address the app opened, and this page paints that
  // sentence rather than one of its own.
  const [extensionStatus, setExtensionStatus] = useState<string | null>(null);
  const [extensionBusy, setExtensionBusy] = useState(false);
  const [inviteCode, setInviteCode] = useState("");
  const [inviteStatus, setInviteStatus] = useState<string | null>(null);
  const [inviteBusy, setInviteBusy] = useState(false);
  // The Models pane's second, additive line: the app probes three loopback
  // ports on a worker thread. It is read apart from the account's own model
  // route, so a refusal of one never blanks the other.
  const [localServers, setLocalServers] = useState<string | null>(null);
  const [localServersRefusal, setLocalServersRefusal] = useState<
    string | null
  >(null);
  // The providers beside the account's picker: the local servers and the
  // keyed free tiers. A key is typed on this page and held in the app's
  // process only -- the box is cleared on the answer and no row ever paints
  // a key back -- so nothing here persists one.
  const [providers, setProviders] = useState<ProvidersView | null>(null);
  const [providerForm, setProviderForm] = useState("groq");
  const [providerKey, setProviderKey] = useState("");
  const [providerAccount, setProviderAccount] = useState("");
  const [providerBusy, setProviderBusy] = useState<string | null>(null);
  const [providerRefusal, setProviderRefusal] = useState<string | null>(null);
  const [providerNotice, setProviderNotice] = useState<string | null>(null);
  // The voice pane's read answers the whole settings surface plus the pane's
  // own line, so the pane press and the Refresh press paint it the same way --
  // and the line is the app's, never a sentence rebuilt here.
  const applyVoices = (held: SettingsVoicesAnswer) => {
    setData(held);
    setVoices(held.voices ?? null);
    setPaneLines((lines) => ({ ...lines, voice: held.line }));
  };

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
      applyVoices(await call<SettingsVoicesAnswer>("settings.voices", 15_000));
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

  // The local servers' line is its own read: no account route and no key, so
  // the shell's Models pane paints it on a press even in a window with no
  // link, and a refusal leaves the account's model line where it is.
  const readLocalServers = async () => {
    setLocalServersRefusal(null);
    try {
      const answer = await call<SettingsPaneAnswer>(
        "settings.local_servers",
        20_000,
      );
      setLocalServers(answer.line);
    } catch (failure) {
      setLocalServers(null);
      setLocalServersRefusal(sentence(failure));
    }
  };

  const readProviders = async () => {
    setProviderRefusal(null);
    try {
      const answer = await call<ProvidersAnswer>("providers.snapshot");
      setProviders(answer.providers);
    } catch (failure) {
      setProviderRefusal(sentence(failure));
    }
  };

  // One press on the providers' form: one command, and its answer is the
  // whole sheet's state again. The key goes to the app and is never painted
  // back: the box clears on the answer, and a refusal is the app's own words
  // without the key in them.
  const providerPress = async (
    command: string,
    extra: Record<string, unknown>,
    notice: string,
  ) => {
    if (providerBusy) return;
    setProviderBusy(command);
    setProviderRefusal(null);
    setProviderNotice(null);
    try {
      const answer = await call<ProvidersAnswer>(command, 20_000, extra);
      setProviders(answer.providers);
      setProviderKey("");
      setProviderNotice(notice);
    } catch (failure) {
      setProviderRefusal(sentence(failure));
    } finally {
      setProviderBusy(null);
    }
  };

  const providerLabel =
    providers?.providers.find((row) => row.id === providerForm)?.label ??
    providerForm;

  // One pane's read: the press that opens a route-backed pane asks its route
  // once. Voice re-reads the inventory it paints; the other four paint the one
  // line the app projected, and Models asks its second line and the
  // providers' sheet after the first.
  const readPane = async (target: Pane) => {
    if (!target.command || paneBusy) return;
    setPaneBusy(target.slug);
    setPaneRefusal(null);
    try {
      if (target.slug === "voice") {
        applyVoices(await call<SettingsVoicesAnswer>(target.command, 15_000));
      } else {
        const answer = await call<SettingsPaneAnswer>(target.command, 20_000);
        setPaneLines((lines) => ({ ...lines, [target.slug]: answer.line }));
      }
    } catch (failure) {
      setPaneRefusal(sentence(failure));
    } finally {
      setPaneBusy(null);
    }
    // The account's model line lands first, then the probe's: the native pane
    // paints them in that order. The probe is its own read, so it does not
    // hold the panel's one ticket: another pane's press is not refused while
    // three loopback ports are being tried.
    if (target.slug === "models") {
      await readLocalServers();
      await readProviders();
    }
  };

  const openPane = (target: Pane) => {
    setPane(target.slug);
    void readPane(target);
  };

  const link = data?.link;
  const updates = data?.updates;
  const paneNote =
    data?.pane_note ??
    "No route in the pinned 258-route table: the service exposes no account setting for this pane.";
  const active = PANES.find((entry) => entry.slug === pane) ?? PANES[0];
  const needle = voiceFilter.trim().toLowerCase();
  const shownVoices = (voices?.voices ?? []).filter((voice) =>
    needle === ""
      ? true
      : voice.name.toLowerCase().includes(needle) ||
        voice.description.toLowerCase().includes(needle),
  );

  const openFreebuff = async () => {
    if (freebuffBusy) return;
    setFreebuffBusy(true);
    try {
      // One press, one handoff. The app picks the product -- Freebuff Desktop
      // when the desktop knows it, the browser otherwise -- and answers with
      // what it opened; this page paints that sentence and nothing else.
      const answer = await call<{ ok: boolean; where: string; sentence: string }>(
        "freebuff.open",
      );
      setFreebuffStatus(answer.sentence);
    } catch (failure) {
      setFreebuffStatus(sentence(failure));
    } finally {
      setFreebuffBusy(false);
    }
  };

  const openExtension = async () => {
    if (extensionBusy) return;
    setExtensionBusy(true);
    try {
      const answer = await call<{ ok: boolean; sentence: string }>("handoff.extension");
      setExtensionStatus(answer.sentence);
    } catch (failure) {
      setExtensionStatus(sentence(failure));
    } finally {
      setExtensionBusy(false);
    }
  };

  // One press, one handoff: the app validates the code, builds the invite URL
  // and opens it in the reader's browser. The page sends nothing itself and
  // keeps no copy of the code beyond this field.
  const redeemInvite = async () => {
    if (inviteBusy || inviteCode.trim() === "") return;
    setInviteBusy(true);
    try {
      const answer = await call<{ ok: boolean; sentence: string }>(
        "handoff.invite",
        15_000,
        { code: inviteCode },
      );
      setInviteStatus(answer.sentence);
    } catch (failure) {
      setInviteStatus(sentence(failure));
    } finally {
      setInviteBusy(false);
    }
  };

  return (
    <div className="page settings-page">
      <div className="top">
        <h1 className="title">Settings</h1>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}

      {/* Muse 14.1's panes, in its order. Selecting one shows its body; a
          route-backed pane reads its route on that same press. */}
      <nav className="settings-panes" aria-label="Settings panes">
        {PANES.map((entry) => (
          <button
            key={entry.slug}
            type="button"
            className={
              pane === entry.slug
                ? "settings-pane-tab current"
                : "settings-pane-tab"
            }
            aria-pressed={pane === entry.slug}
            aria-label={entry.label}
            onClick={() => openPane(entry)}
          >
            {entry.label}
          </button>
        ))}
      </nav>

      {paneRefusal && <p className="note write-refusal">{paneRefusal}</p>}

      <h2 className="section">{active.label}</h2>

      {pane === "account" && (
        <div className="settings-pane">
          {link?.linked ? (
            <div className="linked">
              {/* The native label's own first word, so the two surfaces open
                  the section the same way. */}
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
          <PaneLine line={paneLines.account} />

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
              This page has not read the account&apos;s payment methods yet, so
              it is not claiming there are none.
            </p>
          )}

          {/* Invite redemption is Muse's own page: the code is minted and
              spent on the server, so this opens `muse.ai/invite/<code>` in the
              reader's browser and paints the app's answer. */}
          <h2 className="section">Invites</h2>
          <p className="note">
            {data?.invite_note ??
              "An invite is redeemed on Muse's own site. Paste the code and this opens the invite page in your browser: the app sends nothing and keeps no copy."}
          </p>
          <div className="host-actions">
            <input
              className="search-input"
              aria-label="Invite code"
              placeholder="Invite code"
              value={inviteCode}
              onChange={(event) => setInviteCode(event.target.value)}
            />
            <button
              type="button"
              className="inline-button"
              disabled={inviteBusy || inviteCode.trim() === ""}
              onClick={() => void redeemInvite()}
            >
              {inviteBusy ? "Opening…" : "Redeem invite"}
            </button>
          </div>
          {inviteStatus && <p className="note">{inviteStatus}</p>}
        </div>
      )}

      {pane === "activity" && (
        <div className="settings-pane">
          <PaneLine line={paneLines.activity} />
        </div>
      )}

      {pane === "general" && (
        <div className="settings-pane">
          <p className="note pane-note">{paneNote}</p>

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
                {updating === "update.check" || updates.busy
                  ? "Working…"
                  : updates.check_label}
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

          {/* The extension lives in the reader's browser; Muse installs it
              from its own page, which this row opens. */}
          <h2 className="section">{data?.extension_title ?? "Get the Muse Chrome extension"}</h2>
          <p className="note">
            {data?.extension_note ??
              "The extension lives in your browser, and Muse installs it from its own page. This opens that page; nothing is installed or signed in from here."}
          </p>
          <button
            type="button"
            className="inline-button"
            disabled={extensionBusy}
            onClick={() => void openExtension()}
          >
            {extensionBusy ? "Opening…" : "Open extension page"}
          </button>
          {extensionStatus && <p className="note">{extensionStatus}</p>}
        </div>
      )}

      {pane === "identity" && (
        <div className="settings-pane">
          <PaneLine line={paneLines.identity} />
        </div>
      )}

      {pane === "models" && (
        <div className="settings-pane">
          <PaneLine line={paneLines.models} />
          {/* Freebuff's free tier only runs inside Freebuff's own product, so
              this is a handoff, not a second model provider. The words are the
              app's (`freebuff::CARD_NOTE`), carried in the snapshot so the two
              surfaces cannot drift. */}
          <h2 className="section">Freebuff</h2>
          <p className="note">
            {data?.freebuff_note ??
              "Freebuff's free tier runs inside Freebuff's own product, so this card opens it rather than routing Muse turns to it. The conversation stays in Freebuff, and Muse's model picker above stays Muse-only."}
          </p>
          <button
            type="button"
            className="inline-button"
            disabled={freebuffBusy}
            onClick={() => void openFreebuff()}
          >
            {freebuffBusy ? "Opening…" : "Open Freebuff chat"}
          </button>
          {freebuffStatus && <p className="note">{freebuffStatus}</p>}
          {/* The app's second, additive line, in its own words: a local
              server named beside the account's picker, never a choice made
              here, so the account's selection is untouched. */}
          {localServers && (
            <p className="note pane-line local-servers">{localServers}</p>
          )}
          {localServersRefusal && (
            <p className="note write-refusal">{localServersRefusal}</p>
          )}

          {/* The providers beside the account's picker: a third model source,
              added to the pane rather than replacing the account's choice. A
              key typed here lives in the app's process only, so no row ever
              paints one back. */}
          <h2 className="section">Providers</h2>
          {providerRefusal && (
            <p className="note write-refusal">{providerRefusal}</p>
          )}
          {providerNotice && <p className="note">{providerNotice}</p>}
          {providers ? (
            <>
              <div className="settings-row provider-choice">
                <label className="settings-label" htmlFor="provider-choice">
                  Use
                </label>
                <span className="settings-value">
                  <select
                    id="provider-choice"
                    value={providers.selected ?? "none"}
                    disabled={providerBusy !== null}
                    onChange={(event) =>
                      void providerPress(
                        "providers.select",
                        { provider: event.target.value },
                        "The next turn uses the provider shown here.",
                      )
                    }
                  >
                    <option value="none">The account&apos;s own model</option>
                    {providers.providers.map((row) => (
                      <option key={row.id} value={row.id}>
                        {row.label}
                        {row.keyed && !row.configured ? " (no key)" : ""}
                      </option>
                    ))}
                  </select>
                </span>
              </div>
              <p className="note provider-configured">
                {providers.providers.some((row) => row.keyed && row.configured)
                  ? `A key is held in this process for: ${providers.providers
                      .filter((row) => row.keyed && row.configured)
                      .map((row) => row.label)
                      .join(", ")}.`
                  : "No provider key is held in this process yet."}
              </p>
              <div className="settings-row provider-form">
                <label className="settings-label" htmlFor="provider-form">
                  Provider
                </label>
                <span className="settings-value">
                  <select
                    id="provider-form"
                    value={providerForm}
                    onChange={(event) => setProviderForm(event.target.value)}
                  >
                    {providers.providers
                      .filter((row) => row.keyed)
                      .map((row) => (
                        <option key={row.id} value={row.id}>
                          {row.label}
                        </option>
                      ))}
                  </select>
                </span>
              </div>
              <div className="settings-row provider-key">
                <label className="settings-label" htmlFor="provider-key">
                  Key
                </label>
                <span className="settings-value">
                  <input
                    id="provider-key"
                    type="password"
                    value={providerKey}
                    placeholder="Held in this process only"
                    onChange={(event) => setProviderKey(event.target.value)}
                  />
                </span>
              </div>
              {providerForm === "cloudflare_workers_ai" && (
                <div className="settings-row provider-account">
                  <label className="settings-label" htmlFor="provider-account">
                    Account id
                  </label>
                  <span className="settings-value">
                    <input
                      id="provider-account"
                      value={providerAccount}
                      onChange={(event) => setProviderAccount(event.target.value)}
                    />
                  </span>
                </div>
              )}
              <div className="host-actions">
                <button
                  type="button"
                  className="inline-button"
                  disabled={providerBusy !== null}
                  onClick={() =>
                    void providerPress(
                      "providers.key",
                      {
                        provider: providerForm,
                        key: providerKey,
                        account: providerAccount,
                      },
                      `${providerLabel} holds its key in this process only.`,
                    )
                  }
                >
                  {providerBusy === "providers.key" ? "Holding…" : "Hold key"}
                </button>
                <button
                  type="button"
                  className="inline-button danger"
                  disabled={providerBusy !== null}
                  onClick={() =>
                    void providerPress(
                      "providers.clear",
                      { provider: providerForm },
                      `${providerLabel} no longer holds a key.`,
                    )
                  }
                >
                  {providerBusy === "providers.clear" ? "Clearing…" : "Clear key"}
                </button>
              </div>
            </>
          ) : (
            <p className="note">
              {providerRefusal
                ? "The app has not read its providers yet."
                : "The providers' sheet is not available in this window."}
            </p>
          )}        </div>
      )}

      {pane === "spaces" && (
        <div className="settings-pane">
          <PaneLine line={paneLines.spaces} />
        </div>
      )}

      {(pane === "media" ||
        pane === "notifications" ||
        pane === "privacy") && (
        <div className="settings-pane">
          <p className="note pane-note">{paneNote}</p>
        </div>
      )}

      {pane === "voice" && (
        <div className="settings-pane">
          <PaneLine line={paneLines.voice} />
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
        </div>
      )}

      <div className="foot">
        A policy flip, a connector reset and Sign out go through the app's own
        paths; check, download and restart go through its own updater. The voice
        inventory is read-only: this page can re-read it and narrow it, but
        nothing here picks a voice.
      </div>
    </div>
  );
}
