import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";

/// What the app holds for computer control: one consented portal session and
/// the last screenshot, if any. `bus` is whether this seat has a desktop bus at
/// all -- without one the page says so instead of offering a grant that cannot
/// succeed.
type DesktopSnapshot = {
  ok: boolean;
  granted: boolean;
  pending: boolean;
  devices: number;
  pointer: boolean;
  keyboard: boolean;
  bus: boolean;
  sentence: string;
  shot: { width: number; height: number; png: string } | null;
};

const STEPS: { label: string; dx: number; dy: number }[] = [
  { label: "Pointer left", dx: -40, dy: 0 },
  { label: "Pointer right", dx: 40, dy: 0 },
  { label: "Pointer up", dx: 0, dy: -40 },
  { label: "Pointer down", dx: 0, dy: 40 },
];

/// Computer control: the XDG RemoteDesktop portal, driven from the app.
///
/// The grant is the portal's own dialog, every time; nothing here pre-approves
/// anything. Once granted, the pointer moves relative to where it is, a click
/// is a press and a release, a key is a keysym pressed and released, and a
/// screenshot is one portal request painted from the bytes it returned. The
/// page never guesses what the session can do: it paints the device mask the
/// portal granted.
export function Computer() {
  const [data, setData] = useState<DesktopSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [keysym, setKeysym] = useState("65293");
  const [busy, setBusy] = useState(false);

  const adopt = useCallback((held: DesktopSnapshot) => {
    setData(held);
    setError(held.ok ? null : held.sentence || "The app refused that.");
  }, []);

  const run = useCallback(
    async (cmd: string, extra?: Record<string, unknown>, timeout = 15_000) => {
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      setBusy(true);
      try {
        adopt(await call<DesktopSnapshot>(cmd, timeout, extra));
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(false);
      }
    },
    [adopt],
  );

  const load = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    try {
      adopt(await call<DesktopSnapshot>("desktop.snapshot"));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [adopt]);

  useEffect(() => {
    void load();
  }, [load]);

  // The grant is the portal's answer, not the press's: the press is answered
  // at once with "asking", and the app says when the decision is in. The page
  // reads again then -- it never guesses how long a person takes to decide.
  useEffect(() => {
    window.museDesktopReady = () => {
      void load();
    };
    return () => {
      delete window.museDesktopReady;
    };
  }, [load]);

  const sendKey = () => {
    const value = Number.parseInt(keysym.trim(), 10);
    if (!Number.isFinite(value) || value <= 0) {
      setError("A key is a keysym: a positive whole number, like 65293 for Return.");
      return;
    }
    void run("desktop.key", { keysym: value });
  };

  return (
    <section className="page">
      <div className="top">
        <h1 className="title">Computer</h1>
        <button
          className="refresh"
          disabled={busy || !(data?.bus ?? true) || (data?.pending ?? false)}
          onClick={() => void run("desktop.start")}
        >
          {data?.pending
            ? "Asking…"
            : data?.granted
              ? "Grant again"
              : "Grant control"}
        </button>
      </div>
      <p className="note">
        Control is granted by the desktop's own portal dialog, for one session.
        Muse sends only what this page sends: it does not capture your screen in
        the background, and it keeps no session after this window closes.
      </p>
      {error && <p className="banner">{error}</p>}
      {data?.pending && (
        <p className="note asking">
          The portal is asking for permission. Answer its dialog, and this page
          updates as soon as you do — the window stays usable meanwhile.
        </p>
      )}
      {data && !data.bus && (
        <p className="note">
          This session has no desktop bus, so the portal cannot be asked for
          control.
        </p>
      )}
      {data?.sentence && <p className="note">{data.sentence}</p>}

      {data?.granted ? (
        <>
          <p className="meta">
            Granted: {data.pointer ? "pointer" : ""}
            {data.pointer && data.keyboard ? " and " : ""}
            {data.keyboard ? "keyboard" : ""}
          </p>
          {data.pointer && (
            <div className="section">
              <div className="rows">
                {STEPS.map((step) => (
                  <button
                    key={step.label}
                    className="inline-button"
                    disabled={busy}
                    onClick={() => void run("desktop.pointer", { dx: step.dx, dy: step.dy })}
                  >
                    {step.label}
                  </button>
                ))}
                <button
                  className="inline-button"
                  disabled={busy}
                  onClick={() => void run("desktop.button", { button: 1, state: 1 })}
                >
                  Left press
                </button>
                <button
                  className="inline-button"
                  disabled={busy}
                  onClick={() => void run("desktop.button", { button: 1, state: 0 })}
                >
                  Left release
                </button>
              </div>
            </div>
          )}
          {data.keyboard && (
            <div className="section">
              <label>
                Keysym
                <input
                  className="search-input"
                  value={keysym}
                  onChange={(event) => setKeysym(event.target.value)}
                />
              </label>
              <button className="inline-button" disabled={busy} onClick={sendKey}>
                Press key
              </button>
            </div>
          )}
          <div className="section">
            <button
              className="inline-button"
              disabled={busy}
              onClick={() => void run("desktop.screenshot", undefined, 25_000)}
            >
              Take a screenshot
            </button>
            <button className="inline-button" disabled={busy} onClick={() => void run("desktop.stop")}>
              Stop controlling
            </button>
          </div>
          {data.shot && (
            <figure>
              <img
                src={data.shot.png}
                alt={`Screen capture, ${data.shot.width} by ${data.shot.height}`}
                style={{ maxWidth: "100%" }}
              />
              <figcaption className="meta">
                {data.shot.width}×{data.shot.height}
              </figcaption>
            </figure>
          )}
        </>
      ) : (
        <p className="empty">No control is granted.</p>
      )}
    </section>
  );
}
