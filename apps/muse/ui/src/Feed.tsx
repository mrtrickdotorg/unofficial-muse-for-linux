import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { call, channelAvailable, failureText } from "./api";
import { useHeldRead } from "./held";
import type {
  FeedCard as Card,
  FeedSearchAnswer,
  FeedSearchUnit,
  FeedSnapshot,
  FeedUnitAnswer,
  FeedUnitDetail,
} from "./types";

/// Elements that can carry or load code, a document, or a form: none of
/// them belong in a graphic, and removing the element removes its subtree
/// with it. `<template>` goes too — its content is inert while it sits in
/// a template, but it lives in a separate tree the attribute walk below
/// cannot see into, so it does not get to stay.
const WIDGET_BANNED_ELEMENTS =
  "script, iframe, object, embed, form, base, meta, link, title, frame, frameset, applet, xmp, noembed, noframes, template";

/// Attributes whose value is a URL the element dereferences or navigates
/// to: the places a `javascript:` (or kin) address can hide.
const WIDGET_URL_ATTRIBUTES = [
  "href",
  "src",
  "xlink:href",
  "action",
  "formaction",
  "poster",
];

function openFeedLink(
  event: Pick<Event, "target" | "preventDefault">,
  onOpen: (url: string) => void,
) {
  const anchor = event.target instanceof Element &&
    event.target.closest("a[href], a[xlink\\:href]");
  if (!anchor) return;
  event.preventDefault();
  const raw = anchor.getAttribute("href") ?? anchor.getAttribute("xlink:href");
  let url: URL;
  try {
    // No base: relative addresses must not resolve against the shell.
    url = new URL(raw ?? "");
  } catch {
    return;
  }
  if (url.protocol === "https:" || url.protocol === "http:") onOpen(url.href);
}

/// True when a URL value names a script-bearing scheme. Browsers ignore
/// ASCII whitespace and controls inside a scheme (`java\tscript:` still
/// runs), so the probe strips them everywhere before comparing; the
/// attribute itself is left untouched unless the probe objects.
function isScriptUrl(value: string): boolean {
  const probe = value.replace(/[\u0000-\u0020]+/g, "").toLowerCase();
  return (
    probe.startsWith("javascript:") ||
    probe.startsWith("vbscript:") ||
    probe.startsWith("data:text/html")
  );
}

/// Parse service markup into a fragment with everything script-capable
/// removed: banned elements, every `on*` event-handler attribute, and
/// every script URL in a URL-bearing attribute. Parsing into a
/// `<template>` keeps the walk in fragment context — a leading `<style>`
/// stays with the graphic instead of being hoisted into a document head
/// the way a full-document parse would hoist it — and what survives is
/// what a graphic needs: elements, classes, the service's own `<style>`,
/// and inert attributes.
function sanitizeWidgetHtml(html: string): DocumentFragment {
  const template = document.createElement("template");
  template.innerHTML = html;
  const content = template.content;
  content
    .querySelectorAll(WIDGET_BANNED_ELEMENTS)
    .forEach((el) => el.remove());
  content.querySelectorAll("*").forEach((el) => {
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      if (name.startsWith("on")) {
        el.removeAttribute(attr.name);
      } else if (
        WIDGET_URL_ATTRIBUTES.includes(name) &&
        isScriptUrl(attr.value)
      ) {
        el.removeAttribute(attr.name);
      }
    }
  });
  return content;
}

/// One graphic's markup, in a shadow root: the service's own `<style>` stays
/// inside the widget (no leak into this page), and web links are handed to
/// the app instead of navigating the shell. The markup is
/// sanitized before it is inserted (see `sanitizeWidgetHtml`): a
/// `<script>` element set through `innerHTML` would not run, but inline
/// event handlers would — in this page's realm, where the command bridge
/// answers — so "does not execute" was never the whole promise. The
/// native frame keeps its promise with a caged WebKit view in another
/// process; this page has no second process, so the markup itself is
/// made inert instead.
function WidgetGraphic({ html, onOpen }: { html: string; onOpen: (url: string) => void }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const root = node.shadowRoot ?? node.attachShadow({ mode: "open" });
    root.innerHTML = "";
    root.appendChild(sanitizeWidgetHtml(html));
    // Listen inside the root, before the event target is retargeted to the host.
    const onClick = (event: Event) => openFeedLink(event, onOpen);
    const onAuxClick = (event: Event) => {
      if (event instanceof MouseEvent && event.button === 1) openFeedLink(event, onOpen);
    };
    root.addEventListener("click", onClick);
    root.addEventListener("auxclick", onAuxClick);
    return () => {
      root.removeEventListener("click", onClick);
      root.removeEventListener("auxclick", onAuxClick);
    };
  }, [html, onOpen]);

  return <div className="feed-graphic" ref={host} />;
}

/// The card's hero. A document loaded from `about:blank` cannot read the
/// native cache's `file://` images, so the bytes travel through the command
/// channel as a data URI -- fetched only when the card asks, and never part
/// of the boot payload.
function Hero({ url }: { url: string }) {
  const [src, setSrc] = useState<string | null>(null);
  const [missing, setMissing] = useState(false);

  useEffect(() => {
    if (!url) return;
    if (!channelAvailable()) {
      setMissing(true);
      return;
    }
    let alive = true;
    call<{ data: string | null }>("feed.hero", 30_000, { url })
      .then((answer) => {
        if (!alive) return;
        if (answer.data) setSrc(answer.data);
        else setMissing(true);
      })
      .catch(() => {
        if (alive) setMissing(true);
      });
    return () => {
      alive = false;
    };
  }, [url]);

  if (missing) return null;
  if (!src) return <div className="feed-hero pending" aria-hidden="true" />;
  return <img className="feed-hero" src={src} alt="" />;
}

/// One feed card: the web's shape -- source icon, bold title, relative
/// time, body, hero, and the unit's graphic. Graphics render live only where
/// the native paint proved they load; everywhere else the service's
/// extracted text carries the card.
function FeedCard({
  card,
  onRead,
  onOpen,
}: {
  card: Card;
  onRead: (unitId: string) => void;
  onOpen: (url: string) => void;
}) {
  return (
    <article className="feed-card">
      {card.meta && <div className="feed-meta">{card.meta}</div>}
      <div className="feed-head">
        <span className="feed-icon" aria-hidden="true">
          {card.icon}
        </span>
        <h3 className="feed-title">{card.title}</h3>
        {card.when && <span className="feed-when">{card.when}</span>}
      </div>
      {/* The native body markup: escaped text with its links already
          resolved on the Rust side, the same string the GTK label shows. */}
      {card.body && (
        <p
          className="feed-body"
          onClick={(event) => openFeedLink(event, onOpen)}
          onAuxClick={(event) => {
            if (event.button === 1) openFeedLink(event, onOpen);
          }}
          dangerouslySetInnerHTML={{ __html: card.body }}
        />
      )}
      {card.image_url && <Hero url={card.image_url} />}
      {card.live && card.widget_html ? (
        <WidgetGraphic html={card.widget_html} onOpen={onOpen} />
      ) : (
        card.widget_text && <p className="feed-graphic-text">{card.widget_text}</p>
      )}
      {/* The service's action is a label: its own handler lives in the
          macOS client and no recorded route names it, so there is nothing
          this page could send. */}
      {card.action && (
        <span className="feed-action" title="Read-only in the web slice">
          <span className="feed-action-name">Action</span>
          <span className="feed-action-value">{card.action}</span>
        </span>
      )}
      {card.why && <div className="feed-why">{card.why}</div>}
      {/* Reading one unit does not run the card action or mark it seen. */}
      {card.id && (
        <button
          type="button"
          className="feed-unit-read"
          aria-label={`Read ${card.title}`}
          onClick={() => onRead(card.id)}
        >
          Read this unit
        </button>
      )}
    </article>
  );
}

/// The service's own matches for the query this page ran: plain text, one row
/// per unit, with the fields the card already prints. Nothing here can act on
/// a unit (tap, seen and share are writes the port does not send).
function SearchResults({
  query,
  units,
  onRead,
}: {
  query: string;
  units: FeedSearchUnit[];
  onRead: (unitId: string) => void;
}) {
  return (
    <section className="feed-search-results" aria-label="Feed search results">
      <div className="feed-search-head">
        Results for “{query}” · {units.length} {units.length === 1 ? "unit" : "units"}
      </div>
      {units.length === 0 ? (
        <div className="empty">No units match that search.</div>
      ) : (
        units.map((unit, index) => (
          <article className="feed-search-row" key={unit.unit_id || `hit-${index}`}>
            <div className="feed-search-meta">
              {[unit.kicker, unit.category, unit.edition_local_date]
                .filter(Boolean)
                .join(" · ")}
            </div>
            <h3 className="feed-search-title">
              {unit.emoji ? `${unit.emoji} ` : ""}
              {unit.title}
              {unit.seen && <span className="feed-search-seen">seen</span>}
            </h3>
            {unit.body_md && <p className="feed-search-body">{unit.body_md}</p>}
            {unit.unit_id && (
              <button
                type="button"
                className="feed-unit-read"
                aria-label={`Read ${unit.title}`}
                onClick={() => onRead(unit.unit_id)}
              >
                Read this unit
              </button>
            )}
          </article>
        ))
      )}
    </section>
  );
}

export function Feed() {
  const boot = window.__MUSE_BOOT__;
  const [data, setData] = useState<FeedSnapshot | null>(
    boot && "cards" in boot ? boot : null,
  );
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [linkError, setLinkError] = useState<string | null>(null);

  const openLink = useCallback((url: string) => {
    setLinkError(null);
    void call("feed.open_link", undefined, { url }).catch((failure) => {
      setLinkError(failureText(failure));
    });
  }, []);

  // Opening the page costs nothing on the wire: the native side answers
  // from the cards it already painted.
  const loadSnapshot = useCallback(async (): Promise<FeedSnapshot | null> => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return null;
    }
    try {
      const answer = await call<FeedSnapshot>("feed.snapshot");
      setData(answer);
      setError(null);
      return answer;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
      return null;
    }
  }, []);

  // Refresh reads the feed again, which is what the label promises; the
  // account read can spend seconds on the feed listing.
  const refresh = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      setData(await call<FeedSnapshot>("feed.refresh", 180_000));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  const reading = useHeldRead("feed", loadSnapshot, refresh);

  // The Feed's own search: the service's `feed.search` with a trimmed query,
  // one command per submit, and the last answer held until the next one. The
  // results sit above the held cards and never replace them.
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<FeedSearchUnit[] | null>(null);
  const [searched, setSearched] = useState<string | null>(null);
  const [searchError, setSearchError] = useState<string | null>(null);

  const search = useCallback(async () => {
    const text = query.trim();
    if (!text) {
      setSearchError("Type a word to search the feed.");
      setResults(null);
      setSearched(null);
      return;
    }
    if (searching) return;
    if (!channelAvailable()) {
      setSearchError("The app's command channel is not available in this window.");
      return;
    }
    setSearching(true);
    setSearchError(null);
    try {
      const answer = await call<FeedSearchAnswer>("feed.search", 30_000, {
        query: text,
      });
      setResults(answer.units ?? []);
      setSearched(answer.query || text);
    } catch (failure) {
      setSearchError(failureText(failure));
    } finally {
      setSearching(false);
    }
  }, [query, searching]);

  // One unit read on its own, off the cards or the search results. The
  // section keeps the last good detail while a refusal prints beside it, and
  // a press while a read is in flight says so instead of sending a second.
  const [detail, setDetail] = useState<FeedUnitDetail | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailBusy, setDetailBusy] = useState(false);

  const readUnit = useCallback(
    async (unitId: string) => {
      if (detailBusy) {
        setDetailError("A unit is already being read; wait for its answer.");
        return;
      }
      if (!unitId) {
        setDetailError("That unit has no id to read.");
        return;
      }
      if (!channelAvailable()) {
        setDetailError("The app's command channel is not available in this window.");
        return;
      }
      setDetailBusy(true);
      setDetailError(null);
      try {
        const answer = await call<FeedUnitAnswer>("feed.unit", 30_000, {
          unit_id: unitId,
        });
        setDetail(answer.unit ?? null);
      } catch (failure) {
        setDetailError(failureText(failure));
      } finally {
        setDetailBusy(false);
      }
    },
    [detailBusy],
  );

  const closeUnit = useCallback(() => {
    setDetail(null);
    setDetailError(null);
  }, []);

  const cards = useMemo(() => data?.cards ?? [], [data]);
  const loaded = data?.loaded ?? false;

  // The native probe reads this: how many cards the page holds.
  (window as unknown as { __MUSE_ROWS__?: number }).__MUSE_ROWS__ = cards.length;

  const count =
    cards.length === 0
      ? ""
      : data && data.total > cards.length
        ? `${cards.length} of ${data.total} units`
        : `${cards.length} units`;

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Feed</h1>
        <span className="count">{count}</span>
        <button className="refresh" onClick={() => void refresh()} disabled={busy}>
          {busy ? "Refreshing…" 
            : "Refresh"}
        </button>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}
      {linkError && <div className="banner" role="alert">{linkError}</div>}
      {data?.error && <div className="banner">The last read failed: {data.error}</div>}

      {loaded && data?.prompt && (
        <section className="feed-prompt">
          <div className="feed-prompt-label">Your feed prompt</div>
          <p className="feed-prompt-text">{data.prompt}</p>
        </section>
      )}
      {loaded && data?.status && (
        <div className="feed-status">{data.status}</div>
      )}

      <form
        className="feed-search"
        onSubmit={(event) => {
          event.preventDefault();
          void search();
        }}
      >
        <label className="feed-search-label" htmlFor="feed-search">
          Search the feed
        </label>
        <input
          id="feed-search"
          className="feed-search-input"
          value={query}
          placeholder="Search the feed"
          onChange={(event) => setQuery(event.target.value)}
        />
        <button className="feed-search-go" type="submit" disabled={searching}>
          {searching ? "Searching…" : "Search"}
        </button>
      </form>
      {searchError && <div className="banner feed-search-error">{searchError}</div>}
      {results && searched && (
        <SearchResults query={searched} units={results} onRead={(unitId) => void readUnit(unitId)} />
      )}

      {(detail || detailError) && (
        <section className="feed-unit" aria-label="Feed unit detail">
          <div className="feed-unit-head">
            <h2 className="feed-unit-title">
              {detail ? detail.title : "One unit"}
            </h2>
            <button type="button" className="feed-unit-close" onClick={closeUnit}>
              Close
            </button>
          </div>
          {detailError && (
            <div className="banner feed-unit-error">{detailError}</div>
          )}
          {detail && (
            <>
              <div className="feed-unit-meta">
                {[detail.kicker, detail.category, detail.edition_local_date]
                  .filter(Boolean)
                  .join(" · ")}
                {detail.seen ? " · seen" : ""}
              </div>
              {detail.emoji && (
                <div className="feed-unit-emoji" aria-hidden="true">
                  {detail.emoji}
                </div>
              )}
              {/* The body is text, never markup: the bridge sends the
                  service's markdown as a string and this page does not
                  render it. */}
              {detail.body_md && <p className="feed-unit-body">{detail.body_md}</p>}
              {/* A hero_image attachment carries its picture and the
                  social source's name and icon; the reference client
                  renders them from the payload rather than fetching a
                  route, and so does this page. */}
              {detail.image_url && <Hero url={detail.image_url} />}
              {detail.social_source_name && (
                <div className="feed-unit-source">
                  {detail.social_source_icon_url && (
                    <img
                      className="feed-source-icon"
                      src={detail.social_source_icon_url}
                      alt=""
                    />
                  )}
                  {detail.social_source_name}
                </div>
              )}
              {detail.why && <p className="feed-unit-why">{detail.why}</p>}
              {detail.attachment_kind && detail.attachment_kind !== "none" && (
                <div className="feed-unit-attachment">
                  Graphic: {detail.attachment_kind}
                </div>
              )}
            </>
          )}
        </section>
      )}

      {!loaded ? (
        <div className="empty">
          {reading
            ? "Reading your feed now. It will appear here when the answer lands."
            : "Your feed has not loaded yet. Press Refresh to read it — nothing here claims it is empty."}
        </div>
      ) : cards.length === 0 ? (
        <div className="empty">No units in this edition.</div>
      ) : (
        <div className="feed-cards">
          {cards.map((card, index) => (
            <FeedCard
              key={card.id || `card-${index}`}
              card={card}
              onRead={(unitId) => void readUnit(unitId)}
              onOpen={openLink}
            />
          ))}
        </div>
      )}

    </div>
  );
}
