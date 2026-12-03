import { useCallback, useState } from "react";
import { call, channelAvailable } from "./api";

/// What the window answers for the in-app browser: whether its window is open
/// and where it is. The window owns the page; this shell owns the controls.
type BrowserState = {
  ok: boolean;
  open: boolean;
  url: string;
};

/// The Browser page: an address bar and the four things a browser needs, over
/// a separate window the app opens for the page. The page itself is a Tauri
/// webview of the URL -- a real browser surface inside the app, not a frame
/// (most sites refuse framing) and not the desktop's browser.
///
/// `browser.*` is answered by the window, not by the app: it owns the browser
/// window, so a missing window is the only failure the page can meet.
export function Browser() {
  const [state, setState] = useState<BrowserState | null>(null);
  const [address, setAddress] = useState("https://");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const adopt = useCallback((held: BrowserState) => {
    setState(held);
    if (held.url) setAddress(held.url);
    setError(held.ok ? null : "The browser window could not answer.");
  }, []);

  const run = useCallback(
    async (cmd: string, extra?: Record<string, unknown>) => {
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      setBusy(true);
      try {
        adopt(await call<BrowserState>(cmd, 10_000, extra));
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setBusy(false);
      }
    },
    [adopt],
  );

  // A URL is normalised here so the window is asked to open something that can
  // be opened: an address without a scheme is an https address, and anything
  // that is not http(s) is refused before it reaches the window.
  const open = () => {
    const typed = address.trim();
    if (!typed) {
      setError("Type an address first.");
      return;
    }
    let url = typed;
    if (!/^[a-z][a-z0-9+.-]*:/i.test(url)) url = `https://${url}`;
    if (!/^https?:\/\//i.test(url)) {
      setError("The in-app browser opens http and https addresses only.");
      return;
    }
    void run("browser.open", { url });
  };

  return (
    <section className="page">
      <div className="top">
        <h1 className="title">Browser</h1>
        <button className="refresh" disabled={busy} onClick={open}>
          Open
        </button>
      </div>
      <form
        className="section"
        onSubmit={(event) => {
          event.preventDefault();
          open();
        }}
      >
        <input
          className="search-input"
          aria-label="Address"
          value={address}
          onChange={(event) => setAddress(event.target.value)}
          placeholder="https://example.com"
        />
      </form>
      <div className="rows">
        <button
          className="inline-button"
          disabled={busy || !state?.open}
          onClick={() => void run("browser.back")}
        >
          Back
        </button>
        <button
          className="inline-button"
          disabled={busy || !state?.open}
          onClick={() => void run("browser.forward")}
        >
          Forward
        </button>
        <button
          className="inline-button"
          disabled={busy || !state?.open}
          onClick={() => void run("browser.reload")}
        >
          Reload
        </button>
        <button
          className="inline-button"
          disabled={busy || !state?.open}
          onClick={() => void run("browser.close")}
        >
          Close
        </button>
      </div>
      {error && <p className="banner">{error}</p>}
      {state ? (
        <p className="note">
          {state.open
            ? `The browser window is open at ${state.url}.`
            : "The browser window is closed."}
        </p>
      ) : (
        <p className="note">
          The in-app browser opens a window of its own, inside the app: type an
          address and press Open. Muse does not read the page you visit.
        </p>
      )}
    </section>
  );
}
