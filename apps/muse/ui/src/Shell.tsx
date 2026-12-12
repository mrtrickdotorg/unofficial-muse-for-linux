import { useCallback, useEffect, useRef, useState, type ComponentType } from "react";
// The rail's icons are the native ones, inlined at build time: the same SVGs
// the GTK rail paints, so the two rails cannot drift apart while both exist.
import chatIcon from "../../assets/icons/chat.svg?raw";
import ideasIcon from "../../assets/icons/ideas.svg?raw";
import libraryIcon from "../../assets/icons/library.svg?raw";
import menuIcon from "../../assets/icons/menu.svg?raw";
import monitorIcon from "../../assets/icons/monitor.svg?raw";
import newIcon from "../../assets/icons/new.svg?raw";
import searchIcon from "../../assets/icons/search.svg?raw";
import shapesIcon from "../../assets/icons/shapes.svg?raw";
import tasksIcon from "../../assets/icons/tasks.svg?raw";
import upcomingIcon from "../../assets/icons/upcoming.svg?raw";
import { call, channelAvailable } from "./api";
import { Activity } from "./Activity";
import { Browser } from "./Browser";
import { Computer } from "./Computer";
import { Connections } from "./Connections";
import { SharedAgents } from "./SharedAgents";
import { Calendar } from "./Calendar";
import { Connectors } from "./Connectors";
import { QuickChat } from "./QuickChat";
import { Contacts } from "./Contacts";
import { Chat } from "./Chat";
import { Feed } from "./Feed";
import { Goals } from "./Goals";
import { Ideas } from "./Ideas";
import { Library } from "./Library";
import { LocalHost } from "./LocalHost";
import { Mail } from "./Mail";
import { Memory } from "./Memory";
import { Notes } from "./Notes";
import { Search } from "./Search";
import { Settings } from "./Settings";
import { Tasks } from "./Tasks";
import { Threads } from "./Threads";
import { Upcoming } from "./Upcoming";
import { PageNav } from "./navigation";
import type { HistoryRow, ShellSnapshot } from "./types";

/// The page components the shell can show, by the name the app's page list
/// uses. A name without a component still gets its rail button -- the shell
/// says the page is missing rather than hiding it.
const COMPONENTS: Record<string, ComponentType> = {
  chat: Chat,
  threads: Threads,
  tasks: Tasks,
  upcoming: Upcoming,
  library: Library,
  feed: Feed,
  browser: Browser,
  computer: Computer,
  search: Search,
  memory: Memory,
  calendar: Calendar,
  mail: Mail,
  contacts: Contacts,
  notes: Notes,
  ideas: Ideas,
  goals: Goals,
  connections: Connections,
  shared_agents: SharedAgents,
  settings: Settings,
  activity: Activity,
  connectors: Connectors,
  localhost: LocalHost,
};

/// Each page's rail icon: the native `rail_glyph` set where it has one, and a
/// sensible sibling for the pages the native rail does not carry.
const ICONS: Record<string, string> = {
  chat: chatIcon,
  threads: libraryIcon,
  tasks: tasksIcon,
  upcoming: upcomingIcon,
  library: shapesIcon,
  feed: libraryIcon,
  browser: shapesIcon,
  computer: monitorIcon,
  search: searchIcon,
  memory: libraryIcon,
  calendar: tasksIcon,
  mail: libraryIcon,
  contacts: libraryIcon,
  notes: libraryIcon,
  ideas: ideasIcon,
  goals: tasksIcon,
  // Connections borrows the Library glyph rather than inventing one.
  connections: libraryIcon,
  // Shared Agents borrows the Library glyph rather than inventing one.
  shared_agents: libraryIcon,
  settings: menuIcon,
  // The log's icon is the clock the native rail uses for Tasks, and the
  // pages the native rail does not carry borrow a sibling rather than
  // inventing a glyph.
  activity: tasksIcon,
  // The connectors page borrows the Library glyph rather than inventing one.
  connectors: shapesIcon,
  localhost: monitorIcon,
};

/// Pages the rail leaves to the drawer's page list. The rail is the app's own
/// destinations; the provider and utility surfaces the port adds -- and the
/// pages that are already one press away in the drawer -- are listed there and
/// still reachable, so eighteen icons do not stack down the side of the window.
///
/// Browser stays on the rail: it is a destination the reader opens on purpose,
/// like Chat or Library. Computer does not: it is a grant-and-leave surface,
/// the same shape as Local host, opened once to let the app control the
/// pointer and keyboard and then left alone -- so it lives in the drawer and
/// the rail stays at nine.
const DRAWER_ONLY = new Set([
  "threads",
  "search",
  "memory",
  "activity",
  "connections",
  "shared_agents",
  "connectors",
  "calendar",
  "mail",
  "contacts",
  "notes",
  "localhost",
  "computer",
]);

function sentence(failure: unknown): string {
  return failure instanceof Error ? failure.message : String(failure);
}

/// The web shell: the rail, the page list, the History list and one page's
/// content, in one window. It is the native window's shape without the native
/// window -- no page data lives here; each page asks its own snapshot over the
/// same channel, and History asks the panel's own listing, so the shell cannot
/// show anything other than what the app holds.
export function Shell() {
  const boot = window.__MUSE_BOOT__;
  const pages = boot && "pages" in boot ? boot.pages : [];
  const [current, setCurrent] = useState(pages[0]?.name ?? "chat");
  // History is the panel's listing. Null means it has not been read: an unread
  // list is not an empty account, and the section says which it is.
  const [history, setHistory] = useState<HistoryRow[] | null>(
    boot && "history" in boot ? boot.history : null,
  );
  const [historyNote, setHistoryNote] = useState<string | null>(null);
  // The account line: the app's own name for the session, which it learns from
  // its first read (see the nudge effect below).
  const [account, setAccount] = useState(boot && "account" in boot ? boot.account : "");
  const [opening, setOpening] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  // The words the Search page opens with: the drawer's entry only points the
  // page at them, and the page's own Run is what reads.
  const [query, setQuery] = useState("");
  const openingRef = useRef<string | null>(null);
  const rail = useRef<HTMLElement | null>(null);
  const drawer = useRef<HTMLElement | null>(null);
  const main = useRef<HTMLElement | null>(null);
  const searchBox = useRef<HTMLInputElement | null>(null);

  const loadHistory = useCallback(async () => {
    if (!channelAvailable()) {
      setHistoryNote("The app's command channel is not available in this window.");
      return;
    }
    try {
      const answer = await call<{ rows: HistoryRow[] }>("history.snapshot");
      setHistory(answer.rows ?? []);
      setHistoryNote(null);
    } catch (failure) {
      setHistoryNote(sentence(failure));
    }
  }, []);

  // Refilled on every page visit, the native sidebar's own rule: the listing's
  // open-thread mark and its unread counts move while the window is open.
  useEffect(() => {
    void loadHistory();
  }, [current, loadHistory]);

  // The drawer's account line and History are the app's own read, and the boot
  // payload is painted before that read lands: the app pushes a fresh payload
  // when it names the session, and the window hands it here -- the same nudge
  // the Settings page uses, so there is no timer on this side.
  const adopt = useCallback((snapshot: ShellSnapshot) => {
    if (snapshot.account) setAccount(snapshot.account);
    if (snapshot.history) {
      setHistory(snapshot.history);
      // An empty shell payload can be the paint from before a connect
      // failed; it must not clear the failure's sentence with an empty
      // listing. A successful empty read clears it through loadHistory.
      if (snapshot.history.length > 0) setHistoryNote(null);
    }
  }, []);

  useEffect(() => {
    window.museShellBoot = adopt;
    return () => {
      window.museShellBoot = undefined;
    };
  }, [adopt]);

  // The hook above exists only once this component has mounted, and the window
  // can push between the first paint and that moment. So the page asks its own
  // snapshot once, the way every other page asks one: a push the hook missed is
  // not lost, it is already in the app's answer. One ask per mount, never a
  // poll -- anything named after this arrives through `window.museShellBoot`.
  useEffect(() => {
    let live = true;
    void (async () => {
      if (!channelAvailable()) return;
      try {
        const answer = await call<ShellSnapshot>("shell.snapshot");
        if (live) adopt(answer);
      } catch {
        // The boot payload already painted; a refused read leaves it standing.
      }
    })();
    return () => {
      live = false;
    };
  }, [adopt]);

  // Opening a thread is the panel's own switch, and a fresh chat is that same
  // press with no id. One at a time: a second press while one is in flight
  // would change the thread twice for one intent.
  const openThread = useCallback(
    async (id: string | null) => {
      if (openingRef.current !== null) return;
      openingRef.current = id ?? "new";
      setOpening(id ?? "new");
      try {
        await call(id ? "history.open" : "chat.new", 15_000, id ? { thread: id } : undefined);
        setCurrent("chat");
        // The listing's open thread mark moved: re-read the panel's own rows.
        await loadHistory();
      } catch (failure) {
        setHistoryNote(sentence(failure));
      } finally {
        openingRef.current = null;
        setOpening(null);
      }
    },
    [loadHistory],
  );

  const runSearch = () => {
    setQuery(search.trim());
    setCurrent("search");
  };

  // Landing the account's master chat once at launch, the same choice the
  // native window makes: the service's primary row, the listing's first row
  // as fallback, nothing when the account has no conversations. The landing
  // press opens the thread without navigating -- the shell's boot page stays
  // -- and never repeats, so a later poll cannot re-open it and a press the
  // reader makes while it is in flight is never stepped on.
  const landOpen = useCallback(async (id: string) => {
    if (openingRef.current !== null) return;
    openingRef.current = id;
    try {
      await call("history.open", 15_000, { thread: id });
    } catch (failure) {
      // A refused launch read leaves the drawer's own rows standing, and says
      // why: the same note a failed History read writes.
      setHistoryNote(sentence(failure));
    } finally {
      openingRef.current = null;
    }
  }, []);
  const landedRef = useRef(false);
  useEffect(() => {
    if (landedRef.current) return;
    // No read yet: the launch waits for the first one.
    if (!history) return;
    const master = history.find((row) => row.primary) ?? history[0];
    // A listing read before the account's own threads arrive is empty, and
    // deciding on that read left the transcript blank for good: the drawer
    // filled in and nothing was ever opened. The launch lands when there is a
    // thread to land on; the one decision is made then, and a listing that
    // already names an open thread (the panel's restored one, or a press the
    // reader made) is left alone rather than stepped on.
    if (!master) return;
    if (history.some((row) => row.current)) {
      landedRef.current = true;
      return;
    }
    landedRef.current = true;
    void landOpen(master.id);
  }, [history, landOpen]);

  // The app's keyboard map, on the window so a press lands wherever focus is:
  // Ctrl+K reaches search, Ctrl+N a fresh thread, Ctrl+, settings, and F6 walks
  // the three panes this window has (Ctrl on the press is the browser's own
  // Meta on a Mac keyboard). Escape only leaves the search box: the shell has
  // no hidden drawer for it to fold.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const modifier = event.ctrlKey || event.metaKey;
      if (modifier && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchBox.current?.focus();
        return;
      }
      if (modifier && event.key.toLowerCase() === "n") {
        event.preventDefault();
        void openThread(null);
        return;
      }
      if (modifier && event.key === ",") {
        event.preventDefault();
        setCurrent("settings");
        return;
      }
      if (event.key === "F6") {
        event.preventDefault();
        const panes = [rail.current, drawer.current, main.current].filter(
          (pane): pane is HTMLElement => pane !== null,
        );
        if (panes.length === 0) return;
        const at = panes.indexOf(document.activeElement as HTMLElement);
        const step = event.shiftKey ? -1 : 1;
        panes[(at + step + panes.length) % panes.length]?.focus();
        return;
      }
      if (event.key === "Escape" && document.activeElement === searchBox.current) {
        event.preventDefault();
        searchBox.current?.blur();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openThread]);

  const renderPage = () => {
    if (current === "search") {
      // Keyed by the words, so the drawer's entry can hand the page a new
      // query without the page having to watch a prop.
      // A result row is a conversation: the shell opens it with the same
      // press the drawer's History rows use.
      return (
        <Search
          key={`search:${query}`}
          initialQuery={query}
          onOpenThread={(id) => void openThread(id)}
        />
      );
    }
    const Page = COMPONENTS[current];
    if (Page) return <Page key={current} />;
    return (
      <div className="page">
        <div className="top">
          <h1 className="title">{pages.find((page) => page.name === current)?.title}</h1>
        </div>
        <p className="note">This page has no web view yet; the native window still carries it.</p>
      </div>
    );
  };

  return (
    <div className="shell">
      <nav ref={rail} className="shell-rail" aria-label="Pages" tabIndex={-1}>
        {pages
          .filter((page) => !DRAWER_ONLY.has(page.name))
          .map((page) => (
          <button
            key={page.name}
            type="button"
            className={`shell-rail-page${page.name === current ? " current" : ""}`}
            aria-label={page.title}
            aria-current={page.name === current ? "page" : undefined}
            title={page.title}
            onClick={() => setCurrent(page.name)}
          >
            <span
              className="shell-rail-glyph"
              aria-hidden="true"
              // Static, bundled markup: the app's own icon files, never input.
              dangerouslySetInnerHTML={{ __html: ICONS[page.name] ?? "" }}
            />
          </button>
        ))}
        <span className="shell-rail-spacer" />
      </nav>

      <aside ref={drawer} className="shell-drawer" aria-label="Drawer" tabIndex={-1}>
        <span className="shell-account">{account || "Sign in"}</span>

        <div className="shell-tools">
          <form
            className="shell-search-form"
            role="search"
            onSubmit={(event) => {
              event.preventDefault();
              runSearch();
            }}
          >
            <input
              ref={searchBox}
              type="search"
              className="shell-search"
              aria-label="Search the account"
              placeholder="Search"
              value={search}
              onChange={(event) => setSearch(event.target.value)}
            />
          </form>
          <button
            type="button"
            className="shell-new"
            aria-label="New chat"
            title="New chat"
            disabled={opening !== null}
            onClick={() => void openThread(null)}
          >
            <span
              className="shell-new-glyph"
              aria-hidden="true"
              dangerouslySetInnerHTML={{ __html: newIcon }}
            />
          </button>
        </div>

        <nav className="shell-pages" aria-label="Page list">
          {pages.map((page) => (
            <button
              key={page.name}
              type="button"
              className={`shell-drawer-page${page.name === current ? " current" : ""}`}
              aria-current={page.name === current ? "page" : undefined}
              onClick={() => setCurrent(page.name)}
            >
              {page.title}
            </button>
          ))}
        </nav>

        <h2 className="shell-section">History</h2>
        {historyNote && <p className="note shell-history-note">{historyNote}</p>}
        {history === null ? (
          <p className="note shell-history-note">
            {historyNote ? null : "The app's thread listing has not been read in this window."}
          </p>
        ) : history.length === 0 ? (
          historyNote ? null : (
            <p className="note shell-history-note">
              No threads in the listing yet.
            </p>
          )
        ) : (
          <div className="shell-history">
            {history.map((row) => (
              <button
                key={row.id}
                type="button"
                className={`shell-history-row${row.current ? " current" : ""}`}
                aria-current={row.current ? "true" : undefined}
                disabled={opening !== null}
                onClick={() => void openThread(row.id)}
              >
                {row.text}
              </button>
            ))}
          </div>
        )}

        <span className="shell-build">{boot && "build" in boot ? boot.build : ""}</span>
      </aside>

      <main ref={main} className="shell-main" tabIndex={-1}>
        {/* A page may hand the reader to another surface (Upcoming's waiting
            approvals open Chat); the provider is the shell's own switch. */}
        <PageNav.Provider value={setCurrent}>{renderPage()}</PageNav.Provider>
      </main>

      {/* One compose surface over every page: the same send and the same
          transcript the Chat page uses, so no page is without a way in. */}
      <QuickChat />
    </div>
  );
}
