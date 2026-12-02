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

/// One graphic's markup, in a shadow root: the service's own `<style>` stays
/// inside the widget (no leak into this page), its `<script>` never runs
/// (`innerHTML` does not execute), and link presses are cancelled so a card
/// cannot navigate the window away. The native frame keeps the same promises
/// with a caged WebKit view; this build's WebKit renders no subframe at all
/// (srcdoc and data URLs both come back empty), so the plain-DOM rendering is
/// the one that actually shows the graphic.
function WidgetGraphic({ html }: { html: string }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const root = node.shadowRoot ?? node.attachShadow({ mode: "open" });
    root.innerHTML = html;
    const onClick = (event: Event) => {
      const target = event.target as Element | null;
      if (target && typeof target.closest === "function" && target.closest("a")) {
        event.preventDefault();
      }
    };
    root.addEventListener("click", onClick);
    return () => root.removeEventListener("click", onClick);
  }, [html]);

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
}: {
  card: Card;
  onRead: (unitId: string) => void;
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
        <p className="feed-body" dangerouslySetInnerHTML={{ __html: card.body }} />
      )}
      {card.image_url && <Hero url={card.image_url} />}
      {card.live && card.widget_html ? (
        <WidgetGraphic html={card.widget_html} />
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
      {/* Reading one unit is the only press the web slice offers. The
          writes live on the native Feed page, which the app opens; this
          window cannot reach the bridge's write ops. */}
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
            : "The native Feed page has not loaded yet, so there is nothing to show here. Open Feed in the app, then press Refresh — this window is not claiming your feed is empty."}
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
            />
          ))}
        </div>
      )}

      <div className="foot">
        Web UI slice of the port: read-only, rendered from the same cards the
        native page holds. The Feed's writes (seen, tap, regenerate, reorder,
        prompt delete) live on the native Feed page, which is the page the app
        opens.
      </div>
    </div>
  );
}
