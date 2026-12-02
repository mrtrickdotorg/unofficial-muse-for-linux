import { useCallback, useMemo, useState } from "react";
import { call, channelAvailable } from "./api";
import { useHeldRead } from "./held";
import type { Artifact, LibrarySnapshot } from "./types";

const TABS = ["All", "Spaces", "Files"] as const;
type Tab = (typeof TABS)[number];

const isSpace = (a: Artifact) => a.target_kind === "space";

function relative(ms?: number | null): string {
  if (!ms) return "";
  const days = Math.floor((Date.now() - ms) / 86_400_000);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  if (days < 30) return `${days} days ago`;
  const months = Math.floor(days / 30);
  if (months < 12) return `${months} ${months === 1 ? "month" : "months"} ago`;
  const years = Math.floor(months / 12);
  return `${years} ${years === 1 ? "year" : "years"} ago`;
}

type SpaceWrite = "unshare" | "delete";

/// What the app's `library.share` answer carries. The disclosure confirmation
/// is opaque: it rides back to the app on the Publish press and is never
/// rendered as text.
type ShareAnswer = {
  ok?: boolean;
  slug?: string;
  accepted?: boolean;
  url?: string | null;
  share_type?: string | null;
  needs_disclosure?: boolean;
  disclosure_summary?: string | null;
  disclosure_flags?: string[];
  disclosure_confirmation?: Record<string, unknown> | null;
  error?: string;
};

/// The service's disclosure, held while the reader decides. Nothing has been
/// published at this point: the Publish press is the one that sends it.
type SharePanel = {
  slug: string;
  summary: string | null;
  flags: string[];
  share_type: string;
  confirmation: Record<string, unknown> | null;
};

function Card({
  artifact,
  armed,
  deleteArmed,
  pressing,
  opening,
  onUnshare,
  onDelete,
  onShare,
  onOpen,
  sharing,
}: {
  artifact: Artifact;
  armed: boolean;
  deleteArmed: boolean;
  pressing: SpaceWrite | null;
  opening: boolean;
  sharing: boolean;
  onUnshare: (artifact: Artifact) => void;
  onDelete: (artifact: Artifact) => void;
  onShare: (artifact: Artifact) => void;
  onOpen: (artifact: Artifact) => void;
}) {
  const label = isSpace(artifact)
    ? "space"
    : artifact.format || artifact.kind || "file";
  return (
    <div className="card">
      <h3>{artifact.title}</h3>
      <div className="meta">
        {isSpace(artifact) && <span className="badge space">{label}</span>}
        {artifact.pinned && <span className="badge">pinned</span>}
        <span>{relative(artifact.updated_at_ms)}</span>
      </div>
      {/* The page's writes: a space's unshare and its delete, each addressed by
          the row's own handle and each behind its own arm. The app arms them,
          so the labels here are the app's arms and cannot disagree with the
          native row. */}
      {isSpace(artifact) && artifact.slug && (
        <div className="card-actions">
          {/* Opening a space is a read: it fetches the export the native row's
              Export press fetches, and the app draws the preview window, so
              this page never renders the service's markup itself. */}
          <button
            type="button"
            className="inline-button"
            disabled={opening}
            onClick={() => onOpen(artifact)}
            title="Open this space's export in its own window"
          >
            {opening ? "Opening…" : "Open"}
          </button>
          <button
            type="button"
            className={`inline-button danger${armed ? " armed" : ""}`}
            disabled={pressing !== null}
            onClick={() => onUnshare(artifact)}
            title={
              armed
                ? "Press again to unshare this space"
                : "Unsharing makes the space private"
            }
          >
            {pressing === "unshare"
              ? "Unsharing…"
              : armed
                ? "Confirm unshare"
                : "Unshare"}
          </button>
          {/* Sharing is the one write here that creates something public, so
              it asks the app first and paints the service's own disclosure
              before this page sends the Publish press. */}
          <button
            type="button"
            className="inline-button"
            disabled={pressing !== null || sharing}
            onClick={() => onShare(artifact)}
            title="Publishing a space makes it readable by anyone with its link"
          >
            {sharing ? "Sharing…" : "Share"}
          </button>
          <button
            type="button"
            className={`inline-button danger${deleteArmed ? " armed" : ""}`}
            disabled={pressing !== null}
            onClick={() => onDelete(artifact)}
            title={
              deleteArmed
                ? "Press again to delete this space"
                : "Deleting the space is permanent"
            }
          >
            {pressing === "delete"
              ? "Deleting…"
              : deleteArmed
                ? "Confirm delete"
                : "Delete space"}
          </button>
        </div>
      )}
    </div>
  );
}

export function Library() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<LibrarySnapshot | null>(
    boot && "artifacts" in boot ? boot : null,
  );
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<Tab>("All");
  const [query, setQuery] = useState("");
  // What the app's last unshare answer said: armed, accepted, refused or
  // unproven. The page keeps no arm of its own.
  const [note, setNote] = useState<string | null>(null);
  const [pressing, setPressing] = useState<{ slug: string; write: SpaceWrite } | null>(
    null,
  );
  // The space whose Open is on the wire. Opening is a read, so it has no arm:
  // one press asks the app to export that space and draw its preview window.
  const [opening, setOpening] = useState<string | null>(null);
  // The space whose share is on the wire, and the service's disclosure while
  // the reader decides. One share at a time: a second press is refused in
  // words rather than queued behind the first.
  const [sharing, setSharing] = useState<string | null>(null);
  const [sharePanel, setSharePanel] = useState<SharePanel | null>(null);

  // Opening the page costs nothing on the wire: the native side answers
  // from the rows it already holds, which is the same list the boot payload
  // came from.
  const loadSnapshot = useCallback(async (): Promise<LibrarySnapshot | null> => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return null;
    }
    try {
      const answer = await call<LibrarySnapshot>("library.snapshot");
      setData(answer);
      setError(null);
      return answer;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
      return null;
    }
  }, []);

  // Refresh reads the service again, which is what the label promises. A
  // listing has taken 27 s against this service, so the wait is generous
  // rather than a premature "timed out" over rows that are about to arrive.
  const refresh = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(await call<LibrarySnapshot>("library.refresh", 120_000));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  const reading = useHeldRead("library", loadSnapshot, refresh);

  // A space's Open: the app exports it and draws the preview window, so this
  // page never renders the service's markup. The reply carries only the facts
  // about the window the app opened.
  const openSpace = useCallback(
    async (artifact: Artifact) => {
      const slug = artifact.slug;
      if (!slug || opening) return;
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      setOpening(slug);
      try {
        const answer = await call<
          { ok?: boolean; opened?: boolean; title?: string; error?: string }
        >("library.open-space", 60_000, { slug });
        if (answer.ok === false) {
          setNote(`The app could not open that space: ${answer.error ?? "refused"}.`);
        } else {
          setNote(
            `Opened "${answer.title ?? artifact.title}" in its own preview window.`,
          );
        }
      } catch (failure) {
        setNote(
          `The app did not answer the open: ${
            failure instanceof Error ? failure.message : String(failure)
          }`,
        );
      } finally {
        setOpening(null);
      }
    },
    [opening],
  );

  // A space's Share: one command to the app, which sends the service's own
  // `spaces.share` and hands back either a published link or the disclosure
  // the reader must accept. A disclosure is not a publish: the Publish press
  // is the one that carries the confirmation token back.
  const shareSpace = useCallback(
    async (
      slug: string,
      confirmation?: Record<string, unknown> | null,
      shareType = "cloudflare",
    ) => {
      if (!slug) return;
      if (sharing) {
        setNote("One share is already in flight. Wait for it to answer.");
        return;
      }
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      const extra: Record<string, unknown> = {
        slug,
        share_type: shareType,
      };
      if (confirmation) extra.confirmation = confirmation;
      setSharing(slug);
      try {
        const answer = await call<ShareAnswer>("library.share", 40_000, extra);
        if (answer.needs_disclosure) {
          setSharePanel({
            slug,
            summary: answer.disclosure_summary ?? null,
            flags: answer.disclosure_flags ?? [],
            share_type: answer.share_type ?? "cloudflare",
            confirmation: answer.disclosure_confirmation ?? null,
          });
          setNote(
            "Nothing has been published yet: review what becomes public, then press Publish.",
          );
        } else if (answer.accepted && answer.url) {
          setSharePanel(null);
          setNote(`Published: ${answer.url}`);
        } else {
          setSharePanel(null);
          setNote("The service did not share it. Nothing changed.");
        }
        setError(null);
      } catch (failure) {
        // A refusal is the app's sentence, and the rows stay as they were.
        setNote(
          `The app did not take the press: ${
            failure instanceof Error ? failure.message : String(failure)
          }. Nothing changed.`,
        );
      } finally {
        setSharing(null);
      }
    },
    [sharing],
  );

  const publishShare = useCallback(async () => {
    const panel = sharePanel;
    if (!panel) return;
    if (!panel.confirmation) {
      setNote(
        "The service sent no confirmation token, so this space cannot be published from here.",
      );
      return;
    }
    // The service's own type rides back with the token, so the acceptance
    // press asks for exactly what it disclosed.
    await shareSpace(panel.slug, panel.confirmation, panel.share_type);
  }, [sharePanel, shareSpace]);

  // A space write, on the app's one-armed-press rule: the first press sends
  // nothing, the second press on the same row and write sends the app's own
  // path-only DELETE, and the rows that come back are the listing read again.
  // Each write has its own arm in the app, so an armed unshare never stands
  // for a delete.
  const spaceWrite = useCallback(
    async (artifact: Artifact, write: SpaceWrite) => {
      const slug = artifact.slug;
      if (!slug || pressing) return;
      if (!channelAvailable()) {
        setError("The app's command channel is not available in this window.");
        return;
      }
      const route =
        write === "unshare" ? "library.unshare" : "library.delete-space";
      const noun = write === "unshare" ? "unshare" : "delete";
      setPressing({ slug, write });
      try {
        const answer = await call<
          LibrarySnapshot & {
            ok?: boolean;
            accepted?: boolean;
            error?: string;
            reread_error?: string;
          }
        >(route, 120_000, { slug });
        // A refusal is not a listing: an unknown handle answers without rows
        // (and the channel rejects an `ok: false` reply before it gets here),
        // so the held ones stand and only the sentence changes.
        if (answer.ok === false) {
          setNote(
            `The app did not take the press: ${answer.error ?? "refused"}. The listing was left as it was.`,
          );
          return;
        }
        setData({
          artifacts: answer.artifacts ?? [],
          total: answer.total ?? 0,
          armed: answer.armed ?? null,
          delete_armed: answer.delete_armed ?? null,
          // The write's reply carries the listing read that followed it, so it
          // carries that read's flag too: dropping it here would paint a read
          // listing as unread.
          loaded: answer.loaded,
        });
        if (answer.delete_armed) {
          setNote(
            "Nothing has been sent yet: press Confirm delete to send it. Deleting a space is permanent.",
          );
        } else if (answer.armed) {
          setNote("Nothing has been sent yet: press Confirm unshare to send it.");
        } else if (answer.accepted && answer.reread_error) {
          setNote(
            `The service accepted the ${noun}, but the listing could not be read again: ${answer.reread_error}`,
          );
        } else if (answer.accepted) {
          setNote(
            `The service accepted the ${noun}, and the listing was read again.`,
          );
        } else {
          setNote(
            `The service did not ${noun} it. Nothing changed.${answer.error ? ` (${answer.error})` : ""}`,
          );
        }
        setError(null);
      } catch (failure) {
        // A refused press answers `ok: false`, which the channel rejects: the
        // rows must not move for it, and the refusal is shown in the app's own
        // words instead of a blank listing or a generic banner.
        setNote(
          `The app did not take the press: ${
            failure instanceof Error ? failure.message : String(failure)
          }. The listing was left as it was.`,
        );
      } finally {
        setPressing(null);
      }
    },
    [pressing],
  );

  const rows = useMemo(() => {
    const all = data?.artifacts ?? [];
    const needle = query.trim().toLowerCase();
    return all.filter((artifact) => {
      if (needle && !artifact.title.toLowerCase().includes(needle)) return false;
      if (tab === "Spaces") return isSpace(artifact);
      if (tab === "Files") return !isSpace(artifact);
      return true;
    });
  }, [data, query, tab]);

  // The native probe reads this: how many rows the page actually holds.
  (window as unknown as { __MUSE_ROWS__?: number }).__MUSE_ROWS__ =
    (data?.artifacts ?? []).length;

  const pinned = rows.filter((a) => a.pinned);
  const rest = rows.filter((a) => !a.pinned);
  const total = data?.total ?? 0;
  // The snapshot's own flag, and nothing else: an empty listing that was read
  // is not the same as a listing nobody has read.
  const loaded = data?.loaded === true;

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Library</h1>
        <span className="count">
          {loaded && total > 0
            ? `${data!.artifacts.length} of ${total} items`
            : loaded
              ? `${data!.artifacts.length} items`
              : ""}
        </span>
        <button className="refresh" onClick={() => void refresh()} disabled={busy}>
          {busy ? "Refreshing…" : "Refresh"}
        </button>
      </div>

      <input
        className="search"
        placeholder="Quick Open"
        autoComplete="off"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />

      <div className="tabs">
        {TABS.map((name) => (
          <button
            key={name}
            className={`tab${tab === name ? " active" : ""}`}
            onClick={() => setTab(name)}
          >
            {name}
          </button>
        ))}
      </div>

      {error && <div className="banner">Command failed: {error}</div>}
      {note && <div className="note write-note">{note}</div>}

      {sharePanel && (
        <div className="card share-confirm">
          <h3>Share {sharePanel.slug}</h3>
          <p>Before publishing, review what becomes public:</p>
          {sharePanel.summary && <p>{sharePanel.summary}</p>}
          {sharePanel.flags.length > 0 && (
            <ul className="disclosure-flags">
              {sharePanel.flags.map((flag) => (
                <li key={flag}>{flag}</li>
              ))}
            </ul>
          )}
          <div className="card-actions">
            <button
              type="button"
              className="inline-button primary"
              disabled={sharing !== null}
              onClick={() => void publishShare()}
            >
              {sharing ? "Publishing…" : "Publish"}
            </button>
            <button
              type="button"
              className="inline-button"
              disabled={sharing !== null}
              onClick={() => {
                setSharePanel(null);
                setNote("Nothing was published: the share was cancelled.");
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {!loaded ? (
        <div className="empty">
          {reading
            ? "Reading your Library now. It will appear here when the answer lands."
            : "The native Library page has not loaded yet, so there is nothing to show here. Open Library in the app, then press Refresh — this window is not claiming your Library is empty."}
        </div>
      ) : rows.length === 0 ? (
        <div className="empty">
          {query.trim() || tab !== "All"
            ? "Nothing in the Library matches this filter."
            : "Nothing in the Library yet."}
        </div>
      ) : (
        <>
          {pinned.length > 0 && (
            <>
              <div className="section">Pinned</div>
              <div className="grid">
                {pinned.map((a) => (
                  <Card
                    key={a.artifact_ref}
                    artifact={a}
                    armed={data?.armed === a.slug}
                    deleteArmed={data?.delete_armed === a.slug}
                    pressing={
                      pressing && pressing.slug === a.slug
                        ? pressing.write
                        : null
                    }
                    onUnshare={(artifact) => void spaceWrite(artifact, "unshare")}
                    onDelete={(artifact) => void spaceWrite(artifact, "delete")}
                    opening={opening === a.slug}
                    sharing={sharing === a.slug}
                    onShare={(row) => void shareSpace(row.slug ?? "")}
                    onOpen={(row) => void openSpace(row)}
                  />
                ))}
              </div>
            </>
          )}
          {rest.length > 0 && (
            <>
              <div className="section">All</div>
              <div className="grid">
                {rest.map((a) => (
                  <Card
                    key={a.artifact_ref}
                    artifact={a}
                    armed={data?.armed === a.slug}
                    deleteArmed={data?.delete_armed === a.slug}
                    pressing={
                      pressing && pressing.slug === a.slug
                        ? pressing.write
                        : null
                    }
                    onUnshare={(artifact) => void spaceWrite(artifact, "unshare")}
                    onDelete={(artifact) => void spaceWrite(artifact, "delete")}
                    opening={opening === a.slug}
                    sharing={sharing === a.slug}
                    onShare={(row) => void shareSpace(row.slug ?? "")}
                    onOpen={(row) => void openSpace(row)}
                  />
                ))}
              </div>
            </>
          )}
        </>
      )}

      <div className="foot">
        Web UI slice of the port: rendered from the same rows the native page
        holds. Opening a space previews the export the native row fetches;
        sharing one publishes it after the service's own disclosure, and
        unsharing and deleting one are the writes here, each the app's own
        path-only DELETE behind its own armed press.
      </div>
    </div>
  );
}
