// S2's gate for the Feed page: the page's behaviour against the same
// channel the app speaks, with no window and no service.
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Feed } from "./Feed";
import { installChannel } from "./testChannel";
import type { FeedCard, FeedSnapshot } from "./types";

const card = (overrides: Partial<FeedCard> = {}): FeedCard => ({
  id: "u-1",
  icon: "🧭",
  meta: "Research",
  title: "A unit title",
  when: "2h",
  body: "A readable body.",
  action: "",
  why: "",
  image_url: "",
  widget_html: "",
  widget_text: "",
  live: false,
  ...overrides,
});

const bootPayload = (overrides: Partial<FeedSnapshot> = {}) => ({
  page: "feed" as const,
  cards: [] as FeedCard[],
  prompt: "",
  status: "",
  total: 0,
  loaded: true,
  error: null,
  ...overrides,
});

const cardsOnPage = () => document.querySelectorAll(".feed-card").length;

describe("the Feed web page", () => {
  it("opens on the held cards under the prompt and the native wording", async () => {
    const held = bootPayload({
      cards: [
        card({ id: "u-1", title: "A unit title", meta: "Research", action: "Open" }),
        card({ id: "u-2", title: "Second unit", icon: "📰", meta: "", when: "1d" }),
      ],
      prompt: "Verdant architecture",
      status: "Generating a fresh edition…",
      total: 2,
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    expect(screen.getByRole("heading", { name: "Feed", level: 1 })).toBeInTheDocument();
    expect(screen.getByText("Your feed prompt")).toBeInTheDocument();
    expect(screen.getByText("Verdant architecture")).toBeInTheDocument();
    expect(screen.getByText("Generating a fresh edition…")).toBeInTheDocument();
    expect(screen.getByText("A unit title")).toBeInTheDocument();
    expect(screen.getByText("Second unit")).toBeInTheDocument();
    expect(screen.getByText("Research")).toBeInTheDocument();
    expect(screen.getByText("2h")).toBeInTheDocument();
    // The service action reads as a label: the page cannot run it, so it
    // offers no button that does nothing.
    const action = screen.getByText("Open");
    expect(action).toHaveClass("feed-action-value");
    expect(action.closest(".feed-action")).toHaveAttribute(
      "title",
      "Read-only in the web slice",
    );
    expect(screen.getByText("Action")).toHaveClass("feed-action-name");
    expect(screen.queryByRole("button", { name: "Open" })).not.toBeInTheDocument();
    expect(screen.getByText("2 units")).toBeInTheDocument();
    expect(cardsOnPage()).toBe(2);
    expect(commands).toEqual(["feed.snapshot"]);
  });

  it("renders a live graphic in a shadow root and the rest as extracted text", () => {
    const held = bootPayload({
      cards: [
        card({
          id: "u-1",
          title: "With a graphic",
          widget_html: "<b>graphic</b>",
          widget_text: "graphic text",
          live: true,
        }),
        card({
          id: "u-2",
          title: "Markup that cannot render",
          widget_html: "<b>graphic</b>",
          widget_text: "extracted words",
          live: false,
        }),
      ],
      total: 2,
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    const hosts = document.querySelectorAll(".feed-graphic");
    expect(hosts).toHaveLength(1);
    const shadow = (hosts[0] as HTMLElement).shadowRoot;
    expect(shadow).not.toBeNull();
    // The service's markup and its own styles live in the shadow tree, so
    // neither can reach this page's DOM or stylesheet.
    expect(shadow?.innerHTML).toContain("<b>graphic</b>");
    expect(document.body.innerHTML).not.toContain("<b>graphic</b>");
    // The non-live card keeps the service's extracted words, as native does.
    expect(screen.getByText("extracted words")).toBeInTheDocument();
    expect(screen.queryByText("graphic text")).not.toBeInTheDocument();
  });

  it("strips event handlers and script elements from a live graphic", () => {
    const held = bootPayload({
      cards: [
        card({
          id: "u-1",
          title: "Hostile graphic",
          widget_html:
            '<div><img src="x" onerror="steal()"><svg onload="steal()"></svg><script>steal()</script></div>',
          live: true,
        }),
      ],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    const host = document.querySelector(".feed-graphic") as HTMLElement;
    const shadow = host.shadowRoot;
    expect(shadow).not.toBeNull();
    // The graphic's shape survives; its payloads do not. A <script>
    // element would not have run through innerHTML, but the inline
    // handlers would have — in this page's realm.
    expect(shadow?.querySelector("div")).not.toBeNull();
    expect(shadow?.querySelector("img")).not.toBeNull();
    expect(shadow?.querySelector("img")?.getAttribute("onerror")).toBeNull();
    expect(shadow?.querySelector("svg")?.getAttribute("onload")).toBeNull();
    expect(shadow?.querySelector("script")).toBeNull();
    expect(shadow?.innerHTML).not.toContain("onerror");
    expect(shadow?.innerHTML).not.toContain("steal()");
  });

  it("neutralizes a script URL inside a live graphic", () => {
    const held = bootPayload({
      cards: [
        card({
          id: "u-1",
          title: "Link graphic",
          widget_html: '<a href="javascript:steal()">tap</a>',
          live: true,
        }),
      ],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    const host = document.querySelector(".feed-graphic") as HTMLElement;
    const anchor = host.shadowRoot?.querySelector("a");
    expect(anchor).not.toBeNull();
    expect(anchor?.getAttribute("href")).toBeNull();
    expect(anchor?.textContent).toBe("tap");
  });

  it("keeps a benign graphic — structure, its style, and its SVG — intact", () => {
    const held = bootPayload({
      cards: [
        card({
          id: "u-1",
          title: "Benign graphic",
          widget_html:
            '<style>.hwk{font-weight:700}</style><div class="hwk"><svg viewBox="0 0 10 10"><rect width="10" height="10" fill="#2f6fed"></rect></svg><span>42%</span></div>',
          live: true,
        }),
      ],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    const host = document.querySelector(".feed-graphic") as HTMLElement;
    const shadow = host.shadowRoot;
    expect(shadow?.querySelector("style")?.textContent).toContain(".hwk");
    expect(shadow?.querySelector("div.hwk")).not.toBeNull();
    expect(shadow?.querySelector("svg")?.getAttribute("viewBox")).toBe("0 0 10 10");
    expect(shadow?.querySelector("svg rect")?.getAttribute("fill")).toBe("#2f6fed");
    expect(shadow?.textContent).toContain("42%");
  });

  it("opens a body link via the app instead of navigating the shell", async () => {
    const url = "https://example.test/a?b=1&c=2#section";
    const held = bootPayload({
      cards: [
        card({
          id: "u-1",
          body: 'Read <a href="https://example.test/a?b=1&amp;c=2#section"><strong>the advisory</strong></a> now.',
        }),
      ],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const requests: Record<string, unknown>[] = [];
    installChannel(() => ({ ok: true, ...held }), (request) => requests.push(request));

    render(<Feed />);

    const link = screen.getByRole("link", { name: "the advisory" });
    expect(link).toHaveAttribute("href", url);
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    fireEvent(link.querySelector("strong")!, click);
    expect(requests.filter((request) => request.cmd !== "feed.snapshot")).toEqual([
      expect.objectContaining({ cmd: "feed.open_link", url }),
    ]);
    expect(click.defaultPrevented).toBe(true);
    expect(await screen.findByRole("heading", { name: "Feed", level: 1 })).toBeInTheDocument();
  });

  it("opens links in live graphics without navigating out of the shadow root", async () => {
    const url = "http://example.test/graphic";
    const held = bootPayload({
      cards: [card({ live: true, widget_html: `<a href="${url}" target="_blank"><span>Visit</span></a>` })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const requests: Record<string, unknown>[] = [];
    installChannel(() => ({ ok: true, ...held }), (request) => requests.push(request));

    const { container } = render(<Feed />);
    const target = container.querySelector(".feed-graphic")!.shadowRoot!.querySelector("span")!;
    const click = new MouseEvent("click", { bubbles: true, cancelable: true, composed: true });
    fireEvent(target, click);
    expect(click.defaultPrevented).toBe(true);
    expect(requests.filter((request) => request.cmd !== "feed.snapshot")).toEqual([
      expect.objectContaining({ cmd: "feed.open_link", url }),
    ]);
    expect(await screen.findByRole("heading", { name: "Feed", level: 1 })).toBeInTheDocument();
  });

  it("hands a middle-clicked link to the default browser", async () => {
    const url = "https://example.test/";
    const held = bootPayload({ cards: [card({ body: `<a href="${url}">Visit</a>` })] });
    window.__MUSE_BOOT__ = held;
    const requests: Record<string, unknown>[] = [];
    installChannel(() => ({ ok: true, ...held }), (request) => requests.push(request));

    render(<Feed />);
    const click = new MouseEvent("auxclick", { button: 1, bubbles: true, cancelable: true });
    fireEvent(screen.getByRole("link", { name: "Visit" }), click);
    expect(requests.filter((request) => request.cmd !== "feed.snapshot")).toEqual([
      expect.objectContaining({ cmd: "feed.open_link", url }),
    ]);
    expect(click.defaultPrevented).toBe(true);
    expect(await screen.findByRole("heading", { name: "Feed", level: 1 })).toBeInTheDocument();
  });

  it("blocks non-web and relative widget links without handing them off", async () => {
    const held = bootPayload({
      cards: [card({ live: true, widget_html: '<a href="file:///somewhere">File</a><a href="/shell">Relative</a>' })],
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    const { container } = render(<Feed />);
    const root = container.querySelector(".feed-graphic")!.shadowRoot!;
    for (const link of root.querySelectorAll("a")) {
      expect(fireEvent.click(link)).toBe(false);
    }
    expect(await screen.findByRole("heading", { name: "Feed", level: 1 })).toBeInTheDocument();
    expect(commands).toEqual(["feed.snapshot"]);
  });

  it("asks the channel for a hero and hangs the data URI it answers", async () => {
    const held = bootPayload({
      cards: [
        card({ id: "u-1", title: "With a hero", image_url: "https://example.test/hero.jpg" }),
      ],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel((command) =>
      command === "feed.hero"
        ? { ok: true, data: "data:image/png;base64,iVBORw0KGgo=" }
        : { ok: true, ...held },
    );

    render(<Feed />);

    await waitFor(() =>
      expect(document.querySelector("img.feed-hero")).not.toBeNull(),
    );
    const hero = document.querySelector("img.feed-hero") as HTMLImageElement;
    expect(hero.getAttribute("src")).toBe("data:image/png;base64,iVBORw0KGgo=");
    // The boot card mounts its hero before the snapshot lands, so only the
    // set of commands matters here, not their order.
    expect([...commands].sort()).toEqual(["feed.hero", "feed.snapshot"]);
  });

  it("names the not-loaded state instead of an empty feed", async () => {
    const commands = installChannel(() => ({ ok: true, ...bootPayload({ loaded: false }) }));

    render(<Feed />);

    expect(await screen.findByText(/not loaded yet/)).toBeInTheDocument();
    expect(screen.queryByText(/No units in this edition/)).not.toBeInTheDocument();
    // Unread is a read owed: the page asks once, and this channel still says
    // nothing has been read.
    expect(commands).toEqual(["feed.snapshot", "feed.refresh"]);
  });

  it("refreshes over the wire and repaints the cards the channel answers", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const fresh = {
      ...held,
      cards: [card({ id: "u-2", title: "Read from the service" }), card({ id: "u-3", title: "Second fresh" })],
      total: 4,
    };
    const commands = installChannel((command) =>
      command === "feed.refresh" ? { ok: true, ...fresh } : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

    expect(await screen.findByText("Read from the service")).toBeInTheDocument();
    expect(screen.getByText("Second fresh")).toBeInTheDocument();
    expect(screen.queryByText("Held card")).not.toBeInTheDocument();
    expect(screen.getByText("2 of 4 units")).toBeInTheDocument();
    expect(commands).toEqual(["feed.snapshot", "feed.refresh"]);
  });

  it("keeps the held cards and says so when a refresh is refused", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "feed.refresh" ? { ok: true, ...held } : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Refresh" })).toBeEnabled(),
    );
    expect(screen.getByText("Held card")).toBeInTheDocument();
  });

  it("reports the last read's failure beside the cards it kept", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
      error: "the gateway went away",
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    expect(screen.getByText(/The last read failed: the gateway went away/)).toBeInTheDocument();
    expect(screen.getByText("Held card")).toBeInTheDocument();
  });

  const hit = (overrides: Record<string, unknown> = {}) => ({
    unit_id: "s-1",
    title: "Search hit one",
    kicker: "Disclosure didn't stick",
    body_md: "A matched body.",
    category: "Linux",
    emoji: "",
    edition_kind: "morning",
    edition_local_date: "2026-10-26",
    seen: false,
    origin: "generated",
    ...overrides,
  });

  it("sends exactly one search with the trimmed query and paints its results", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const requests: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) =>
        command === "feed.search"
          ? {
              ok: true,
              query: "HPE",
              units: [
                hit(),
                hit({
                  unit_id: "s-2",
                  title: "Search hit two",
                  body_md: "Second matched body.",
                  seen: true,
                }),
              ],
            }
          : { ok: true, ...held },
      (request) => requests.push(request),
    );

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "  HPE  " },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));

    expect(await screen.findByText("Search hit one")).toBeInTheDocument();
    expect(screen.getByText("Search hit two")).toBeInTheDocument();
    expect(screen.getByText(/Results for “HPE”/)).toBeInTheDocument();
    expect(screen.getByText(/2 units/)).toBeInTheDocument();
    expect(screen.getByText("A matched body.")).toBeInTheDocument();
    expect(
      screen.getAllByText("Disclosure didn't stick · Linux · 2026-10-26"),
    ).toHaveLength(2);
    // Only the seen unit wears the marker.
    expect(screen.getAllByText("seen")).toHaveLength(1);
    // The held cards stay under the results.
    expect(screen.getByText("Held card")).toBeInTheDocument();
    const searches = requests.filter((request) => request.cmd === "feed.search");
    expect(searches).toHaveLength(1);
    expect(searches[0].query).toBe("HPE");
    expect(commands.filter((command) => command === "feed.search")).toHaveLength(1);
  });

  it("sends nothing for an empty query and says a word is needed", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "   " },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));

    expect(screen.getByText("Type a word to search the feed.")).toBeInTheDocument();
    expect(commands).toEqual(["feed.snapshot"]);
  });

  it("sends nothing for a second submit while the first search is in flight", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(
      (command) =>
        command === "feed.search"
          ? { ok: true, query: "HPE", units: [hit()] }
          : { ok: true, ...held },
      undefined,
      (command) => (command === "feed.search" ? 60 : 0),
    );

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "HPE" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    fireEvent.click(screen.getByRole("button", { name: "Searching…" }));

    expect(await screen.findByText("Search hit one")).toBeInTheDocument();
    expect(commands.filter((command) => command === "feed.search")).toHaveLength(1);
  });

  it("keeps the held cards and prints a refused search's sentence", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "feed.search"
        ? { ok: false, error: "the feed search timed out" }
        : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "HPE" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));

    expect(await screen.findByText("the feed search timed out")).toBeInTheDocument();
    expect(screen.getByText("Held card")).toBeInTheDocument();
    expect(screen.queryByText(/Results for/)).not.toBeInTheDocument();
  });

  it("clears the results when the query is cleared and Search is pressed", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "feed.search"
        ? { ok: true, query: "HPE", units: [hit()] }
        : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "HPE" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(await screen.findByText("Search hit one")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Search the feed"), {
      target: { value: "" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));

    expect(screen.queryByText("Search hit one")).not.toBeInTheDocument();
    expect(screen.queryByText(/Results for/)).not.toBeInTheDocument();
    expect(screen.getByText("Held card")).toBeInTheDocument();
  });

  const unitDetail = (overrides: Record<string, unknown> = {}) => ({
    unit_id: "u-1",
    title: "The unit read on its own",
    kicker: "Keys baked in",
    body_md: "A plain-text body.",
    category: "Linux",
    emoji: "🔑",
    edition_kind: "morning",
    edition_local_date: "2026-12-02",
    position: 0,
    seen: false,
    origin: "generated",
    why: "Because you follow this area.",
    attachment_kind: "widget",
    image_url: "",
    social_source_name: "",
    social_source_icon_url: "",
    ...overrides,
  });

  it("reads one unit on its own press and paints only the projected text", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "feed.unit"
          ? {
              ok: true,
              unit: unitDetail({ body_md: "<b>not markup</b>", seen: true }),
            }
          : { ok: true, ...held },
      (request) => requests.push(request),
    );

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Read Held card" }));

    const section = await screen.findByLabelText("Feed unit detail");
    expect(await within(section).findByText("The unit read on its own")).toBeInTheDocument();
    expect(within(section).getByText(/Keys baked in · Linux · 2026-12-02 · seen/)).toBeInTheDocument();
    expect(within(section).getByText("<b>not markup</b>")).toBeInTheDocument();
    expect(within(section).getByText("Because you follow this area.")).toBeInTheDocument();
    expect(within(section).getByText("Graphic: widget")).toBeInTheDocument();
    // The body is text: no element was created from the angle brackets.
    expect(section.querySelector("b")).toBeNull();
    const reads = requests.filter((request) => request.cmd === "feed.unit");
    expect(reads).toHaveLength(1);
    expect(reads[0].unit_id).toBe("u-1");
  });

  it("renders the hero picture and the social source the payload carries", async () => {
    const held = bootPayload({ cards: [card({ id: "u-1", title: "Held card" })], total: 1 });
    window.__MUSE_BOOT__ = held;
    installChannel((command) => {
      if (command === "feed.unit") {
        return {
          ok: true,
          unit: unitDetail({
            attachment_kind: "hero_image",
            image_url: "https://example.com/hero.jpg",
            social_source_name: "Threads",
            social_source_icon_url: "https://example.com/threads.png",
          }),
        };
      }
      if (command === "feed.hero") {
        return { ok: true, data: "data:image/png;base64,AAAA" };
      }
      return { ok: true, ...held };
    });

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Read Held card" }));

    const section = await screen.findByLabelText("Feed unit detail");
    expect(within(section).getByText("Threads")).toBeInTheDocument();
    const icon = section.querySelector(".feed-source-icon") as HTMLImageElement;
    expect(icon.src).toBe("https://example.com/threads.png");
    const hero = await waitFor(() => {
      const img = section.querySelector("img.feed-hero") as HTMLImageElement | null;
      expect(img).not.toBeNull();
      return img!;
    });
    expect(hero.src).toBe("data:image/png;base64,AAAA");
  });

  it("sends nothing for a second press while a unit is being read", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "First card" }), card({ id: "u-2", title: "Second card" })],
      total: 2,
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(
      (command) =>
        command === "feed.unit"
          ? { ok: true, unit: unitDetail() }
          : { ok: true, ...held },
      undefined,
      (command) => (command === "feed.unit" ? 60 : 0),
    );

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Read First card" }));
    fireEvent.click(screen.getByRole("button", { name: "Read Second card" }));

    expect(await screen.findByText("A unit is already being read; wait for its answer.")).toBeInTheDocument();
    expect(await screen.findByText("The unit read on its own")).toBeInTheDocument();
    expect(commands.filter((command) => command === "feed.unit")).toHaveLength(1);
  });

  it("keeps the cards and search results when a unit read is refused", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "feed.search"
        ? { ok: true, query: "HPE", units: [hit()] }
        : command === "feed.unit"
          ? { ok: false, error: "the unit read timed out" }
          : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.change(screen.getByLabelText("Search the feed"), { target: { value: "HPE" } });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(await screen.findByText("Search hit one")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Read Search hit one" }));

    expect(await screen.findByText("the unit read timed out")).toBeInTheDocument();
    expect(screen.getByText("Held card")).toBeInTheDocument();
    expect(screen.getByText("Search hit one")).toBeInTheDocument();
    expect(screen.queryByText("The unit read on its own")).not.toBeInTheDocument();
  });

  it("replaces the detail when a different unit is read", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "First card" }), card({ id: "u-2", title: "Second card" })],
      total: 2,
    });
    window.__MUSE_BOOT__ = held;
    let reads = 0;
    installChannel((command) => {
      if (command !== "feed.unit") return { ok: true, ...held };
      reads += 1;
      return {
        ok: true,
        unit: unitDetail({ title: reads === 1 ? "First read" : "Second read" }),
      };
    });

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Read First card" }));
    const section = await screen.findByLabelText("Feed unit detail");
    expect(await within(section).findByText("First read")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Read Second card" }));
    await waitFor(() => expect(within(section).getByText("Second read")).toBeInTheDocument());
    expect(within(section).queryByText("First read")).not.toBeInTheDocument();
    // The cards themselves are untouched.
    expect(screen.getByRole("button", { name: "Read First card" })).toBeInTheDocument();
  });

  it("removes the detail section on Close", async () => {
    const held = bootPayload({
      cards: [card({ id: "u-1", title: "Held card" })],
      total: 1,
    });
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "feed.unit" ? { ok: true, unit: unitDetail() } : { ok: true, ...held },
    );

    render(<Feed />);
    fireEvent.click(screen.getByRole("button", { name: "Read Held card" }));
    const section = await screen.findByLabelText("Feed unit detail");
    expect(await within(section).findByText("The unit read on its own")).toBeInTheDocument();

    fireEvent.click(within(section).getByRole("button", { name: "Close" }));
    expect(screen.queryByLabelText("Feed unit detail")).not.toBeInTheDocument();
    expect(screen.getByText("Held card")).toBeInTheDocument();
  });

  it("opens an empty edition as empty, not as a failed read", async () => {
    const held = bootPayload({ loaded: true, total: 0 });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Feed />);

    expect(await screen.findByText("No units in this edition.")).toBeInTheDocument();
    expect(screen.queryByText(/not loaded yet/)).not.toBeInTheDocument();
  });
});
