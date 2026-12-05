// The web shell's DOM tests: the rail and drawer it builds from the app's page
// list, the History rows it reads from the panel, the entry points that reach
// it, and the keyboard map -- all against the same channel the app speaks.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Shell } from "./Shell";
import { installChannel } from "./testChannel";
import type { ChatSnapshot, SettingsSnapshot, ShellSnapshot } from "./types";

const shell = (over: Partial<ShellSnapshot> = {}): ShellSnapshot & { page: "shell" } => ({
  page: "shell",
  pages: [
    { name: "chat", title: "Chat" },
    { name: "search", title: "Search" },
    { name: "settings", title: "Settings" },
  ],
  account: "Muse",
  build: "build abc1234",
  history: [
    { id: "s-1", text: "📌 A calmer inbox (2 unread)", current: true, primary: false },
    { id: "s-2", text: "(untitled)", current: false, primary: false },
  ],
  ...over,
});

const chat: ChatSnapshot = {
  thread: "s-1",
  title: "A calmer inbox",
  account: "Muse",
  status: null,
  sending: false,
  staged: [],
  unread: 0,
  approvals: { cards: [], loaded: true, note: null },
  rows: [
    {
      kind: "message",
      id: "m-1",
      role: "assistant",
      text: "hello from the shell",
      day: "",
      sent_at: null,
      attachments: [],
      options: [],
      selected: null,
    },
  ],
  loaded: true,
  error: null,
};

const settings: SettingsSnapshot = {
  link: {
    linked: true,
    interpreter: "/tmp/python",
    session_folder: "/tmp/session",
  },
  updates: {
    appimage: false,
    status: "Up to date.",
    busy: false,
    staged: false,
    check_label: "Check for updates",
    action_label: null,
  },
  policy: { loaded: true, rows: [], connectors: [], withheld: 0, note: null },
};

// Each command answers the way the native side would: page snapshots from held
// state, History from the panel's own listing.
const answer = (command: string) => {
  if (command === "chat.snapshot") return { ok: true, ...chat };
  if (command === "settings.snapshot") return { ok: true, ...settings };
  if (command === "notes.snapshot") {
    return {
      ok: true,
      page: "notes",
      rows: [
        {
          id: 1,
          title: "Trip plan",
          preview: "Ferry at 09:00",
          updated: "2026-11-27 09:15 UTC",
          chars: 20,
        },
      ],
      loaded: true,
      busy: false,
      error: null,
      selected: null,
      opening: false,
      openError: null,
      armedDelete: null,
      sentence: "1 note(s).",
      detailSentence: "No note is open. Write one above, or choose a note from the list.",
    };
  }
  if (command === "shell.snapshot") {
    // The shell asks its own state once it has mounted: the boot it painted,
    // unless the test answers with a newer payload for itself.
    const boot = window.__MUSE_BOOT__;
    return { ok: true, ...(boot && "pages" in boot ? boot : shell()) };
  }
  if (command === "history.snapshot") return { ok: true, rows: shell().history };
  if (command === "search.snapshot" || command === "search.run") {
    return { ok: true, query: "", rows: [], total: 0, loaded: false };
  }
  return { ok: true };
};

const rail = () => screen.getByRole("navigation", { name: "Pages" });
const pageList = () => screen.getByRole("navigation", { name: "Page list" });
const drawer = () => screen.getByRole("complementary", { name: "Drawer" });

describe("the web shell", () => {
  it("keeps the rail short: Browser on it, Computer in the page list", async () => {
    window.__MUSE_BOOT__ = shell({
      pages: [
        { name: "chat", title: "Chat" },
        { name: "browser", title: "Browser" },
        { name: "computer", title: "Computer" },
        { name: "settings", title: "Settings" },
      ],
    });
    installChannel(answer);

    render(<Shell />);

    // Browser is a destination the reader opens on purpose; Computer is a
    // grant-and-leave surface, so the rail carries the first and not the
    // second -- and both stay in the page list, one press away.
    expect(within(rail()).getAllByRole("button")).toHaveLength(3);
    expect(within(rail()).getByRole("button", { name: "Browser" })).toBeInTheDocument();
    expect(within(rail()).queryByRole("button", { name: "Computer" })).toBeNull();
    expect(within(pageList()).getByRole("button", { name: "Computer" })).toBeInTheDocument();
    expect(within(pageList()).getByRole("button", { name: "Browser" })).toBeInTheDocument();
  });

  it("builds its rail, page list and History from the app's own lists", async () => {
    window.__MUSE_BOOT__ = shell();
    const commands = installChannel(answer);

    render(<Shell />);

    // The rail carries the app's own destinations; the pages it leaves to the
    // page list (Search here) are still listed, one press away.
    expect(within(rail()).getAllByRole("button")).toHaveLength(2);
    expect(within(pageList()).getAllByRole("button")).toHaveLength(3);
    expect(within(rail()).getByRole("button", { name: "Chat" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    // History is the panel's own wording, verbatim, with the open thread marked
    // and nothing navigated by merely reading it.
    expect(
      within(drawer()).getByRole("button", { name: "📌 A calmer inbox (2 unread)" }),
    ).toHaveAttribute("aria-current", "true");
    expect(within(drawer()).getByRole("button", { name: "(untitled)" })).not.toHaveAttribute(
      "aria-current",
    );
    // The drawer carries the same account and build stamp the native one does.
    expect(within(drawer()).getByText("Muse")).toBeInTheDocument();
    expect(within(drawer()).getByText("build abc1234")).toBeInTheDocument();
    await waitFor(() => expect(commands).toContain("chat.snapshot"));
    expect(commands).toContain("history.snapshot");
    expect(await screen.findByText("hello from the shell")).toBeInTheDocument();
  });

  it("mounts the page a press selects, and asks that page's own snapshot", async () => {
    window.__MUSE_BOOT__ = shell();
    const commands = installChannel(answer);

    render(<Shell />);
    fireEvent.click(within(pageList()).getByRole("button", { name: "Settings" }));

    // The page is the ported Settings component, not a shell imitation of it.
    expect(await screen.findByRole("heading", { name: "Settings", level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(commands).toContain("settings.snapshot"));
    expect(screen.getByText("/tmp/python")).toBeInTheDocument();
    expect(within(pageList()).getByRole("button", { name: "Settings" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(within(pageList()).getByRole("button", { name: "Chat" })).not.toHaveAttribute(
      "aria-current",
    );
    // The page it replaced is gone, not stacked underneath.
    expect(screen.queryByText("hello from the shell")).not.toBeInTheDocument();
  });

  // The shell mounts the Notes component itself, not a shell-shaped copy: the
  // page's own heading, editor and rows come from its own snapshot.
  it("mounts the real Notes page and asks the app for its snapshot", async () => {
    window.__MUSE_BOOT__ = shell({ pages: [{ name: "notes", title: "Notes" }] });
    const commands = installChannel(answer);

    render(<Shell />);

    expect(await screen.findByRole("heading", { name: "Notes", level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(commands).toContain("notes.snapshot"));
    expect(screen.getByLabelText("Note title")).toBeInTheDocument();
    expect(await screen.findByText("Trip plan")).toBeInTheDocument();
    expect(within(pageList()).getByRole("button", { name: "Notes" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  // Upcoming is its own surface, so its rail glyph is its own too: a page that
  // borrowed Tasks' check would read as the same page twice.
  it("gives Upcoming a glyph of its own beside Tasks", () => {
    window.__MUSE_BOOT__ = shell({
      pages: [
        { name: "tasks", title: "Tasks" },
        { name: "upcoming", title: "Upcoming" },
      ],
    });
    installChannel(answer);

    render(<Shell />);

    const glyph = (title: string) =>
      within(rail())
        .getByRole("button", { name: title })
        .querySelector(".shell-rail-glyph")?.innerHTML ?? "";
    expect(glyph("Upcoming")).toContain("<svg");
    expect(glyph("Upcoming")).not.toEqual(glyph("Tasks"));
  });

  it("opens from the rail as well as the page list", async () => {
    window.__MUSE_BOOT__ = shell();
    installChannel(answer);

    render(<Shell />);
    fireEvent.click(within(rail()).getByRole("button", { name: "Settings" }));

    expect(await screen.findByRole("heading", { name: "Settings", level: 1 })).toBeInTheDocument();
  });

  it("opens a thread from History and a fresh chat from its press", async () => {
    window.__MUSE_BOOT__ = shell();
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(answer, (request) => seen.push(request));

    render(<Shell />);
    // The launch opens the listing's first row in flight; the drawer is only
    // pressable once that open has settled (the shell opens one at a time).
    await waitFor(() => expect(within(drawer()).getByRole("button", { name: "New chat" })).toBeEnabled());
    fireEvent.click(within(drawer()).getByRole("button", { name: "(untitled)" }));

    // The row's id is the app's own session id, not a label the page invented.
    // The launch's own open came first, so this reads the press's request.
    await waitFor(() =>
      expect([...seen].reverse().find((request) => request.cmd === "history.open")).toMatchObject({
        thread: "s-2",
      }),
    );
    // Opening a thread is the Chat page's own switch, so the shell shows it.
    expect(await screen.findByText("A calmer inbox", {}, { timeout: 2000 })).toBeInTheDocument();
    // The listing's mark moved: the panel's rows are re-read after the open.
    await waitFor(() =>
      expect(commands.filter((command) => command === "history.snapshot").length).toBeGreaterThan(
        1,
      ),
    );

    await waitFor(() => expect(within(drawer()).getByRole("button", { name: "New chat" })).toBeEnabled());
    fireEvent.click(within(drawer()).getByRole("button", { name: "New chat" }));
    await waitFor(() => expect(commands).toContain("chat.new"));
  });

  it("lands the account's master chat once at launch, from the primary row", async () => {
    window.__MUSE_BOOT__ = shell({
      history: [
        { id: "s-2", text: "(untitled)", current: false, primary: true },
        { id: "s-1", text: "📌 A calmer inbox (2 unread)", current: false, primary: false },
      ],
    });
    const seen: Record<string, unknown>[] = [];
    installChannel(answer, (request) => seen.push(request));

    render(<Shell />);
    // The launch opens the service's own primary id, not the newest row.
    await waitFor(() =>
      expect(seen.find((request) => request.cmd === "history.open")).toMatchObject({
        thread: "s-2",
      }),
    );
    // The landing press happens once: later repaints do not re-open.
    expect(seen.filter((request) => request.cmd === "history.open")).toHaveLength(1);
  });

  it("falls back to the listing's first row when nothing is the primary", async () => {
    window.__MUSE_BOOT__ = shell({
      history: [
        { id: "s-1", text: "📌 A calmer inbox (2 unread)", current: false, primary: false },
        { id: "s-2", text: "(untitled)", current: false, primary: false },
      ],
    });
    const seen: Record<string, unknown>[] = [];
    installChannel(answer, (request) => seen.push(request));

    render(<Shell />);
    await waitFor(() =>
      expect(seen.find((request) => request.cmd === "history.open")).toMatchObject({
        thread: "s-1",
      }),
    );
  });

  it("opens nothing at launch for an account with no conversations", async () => {
    window.__MUSE_BOOT__ = shell({ history: [] });
    const seen: Record<string, unknown>[] = [];
    const emptyAnswer = (command: string) =>
      command === "history.snapshot" ? { ok: true, rows: [] } : answer(command);
    installChannel(emptyAnswer, (request) => seen.push(request));

    render(<Shell />);
    await new Promise((resolve) => setTimeout(resolve, 60));
    expect(seen.filter((request) => request.cmd === "history.open")).toHaveLength(0);
  });

  // The window opens before the app has named the account, so its first listing
  // is empty. That read is not the account's answer: when the threads arrive,
  // the launch opens one instead of leaving the transcript blank forever.
  it("lands on the listing the account's own read fills in after an empty paint", async () => {
    window.__MUSE_BOOT__ = shell({
      account: "",
      history: [],
    });
    const seen: Record<string, unknown>[] = [];
    // The listing the app reads once the account is named: rows, none of them
    // open yet.
    const lateAnswer = (command: string) =>
      command === "history.snapshot"
        ? {
            ok: true,
            rows: [
              { id: "s-1", text: "📌 A calmer inbox (2 unread)", current: false, primary: false },
            ],
          }
        : answer(command);
    installChannel(lateAnswer, (request) => seen.push(request));

    render(<Shell />);
    await waitFor(() =>
      expect(seen.find((request) => request.cmd === "history.open")).toMatchObject({
        thread: "s-1",
      }),
    );
    expect(seen.filter((request) => request.cmd === "history.open")).toHaveLength(1);
  });

  it("hands the drawer's words to the Search page without reading them", async () => {
    window.__MUSE_BOOT__ = shell();
    const commands = installChannel(answer);

    render(<Shell />);
    fireEvent.change(screen.getByRole("searchbox", { name: "Search the account" }), {
      target: { value: "mirror" },
    });
    fireEvent.submit(screen.getByRole("search"));

    // The page opens with the words in its own box; its Run is still the one
    // read, so nothing went to the wire yet.
    const page = within(await screen.findByRole("main")).getByRole("searchbox");
    expect(page).toHaveValue("mirror");
    expect(commands).not.toContain("search.run");
    expect(within(pageList()).getByRole("button", { name: "Search" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  it("runs the app's keyboard map from wherever focus is", async () => {
    window.__MUSE_BOOT__ = shell();
    const commands = installChannel(answer);

    render(<Shell />);
    // The launch open settles first: the map is pressed from a settled shell.
    await waitFor(() =>
      expect(within(drawer()).getByRole("button", { name: "New chat" })).toBeEnabled(),
    );
    const box = screen.getByRole("searchbox", { name: "Search the account" });

    // Ctrl+K reaches the search entry, even from a page that took the focus.
    within(rail()).getByRole("button", { name: "Chat" }).focus();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(document.activeElement).toBe(box);

    // Ctrl+N is a fresh thread, the rail's plus by another route.
    fireEvent.keyDown(window, { key: "n", ctrlKey: true });
    await waitFor(() => expect(commands).toContain("chat.new"));

    // Ctrl+, lands on Settings.
    fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(await screen.findByRole("heading", { name: "Settings", level: 1 })).toBeInTheDocument();

    // F6 walks the three panes this window has, and Shift+F6 walks back.
    fireEvent.keyDown(window, { key: "F6" });
    expect(document.activeElement).toBe(rail());
    fireEvent.keyDown(window, { key: "F6" });
    expect(document.activeElement).toBe(drawer());
    fireEvent.keyDown(window, { key: "F6" });
    expect(document.activeElement).toBe(screen.getByRole("main"));
    fireEvent.keyDown(window, { key: "F6", shiftKey: true });
    expect(document.activeElement).toBe(drawer());

    // Escape leaves the search box; it does not swallow a press meant for the
    // page when the box is not the thing focused.
    box.focus();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(document.activeElement).not.toBe(box);
  });

  it("names an unread History instead of claiming an empty account", async () => {
    window.__MUSE_BOOT__ = shell({ history: null });
    installChannel((command) =>
      command === "history.snapshot"
        ? { ok: false, error: "this window cannot read history" }
        : answer(command),
    );

    render(<Shell />);

    expect(
      await screen.findByText("this window cannot read history"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("No threads in the listing yet."),
    ).not.toBeInTheDocument();
  });

  it("puts a failed connect above an empty History, not an empty account", async () => {
    // A launch that read no listing can still paint an empty boot list: the
    // connect's own sentence must replace the empty claim, or the drawer
    // makes an unreadable account look like one that is simply quiet.
    window.__MUSE_BOOT__ = shell({ history: [] });
    installChannel((command) => {
      if (command === "history.snapshot") {
        return {
          ok: false,
          error:
            "The saved link's connect failed, so History was not read: The account bridge exceeded its time limit.",
        };
      }
      if (command === "shell.snapshot") {
        return { ok: true, ...shell({ history: null }) };
      }
      return answer(command);
    });

    render(<Shell />);

    expect(await screen.findByText(/connect failed/)).toBeInTheDocument();
    expect(
      screen.queryByText("No threads in the listing yet."),
    ).not.toBeInTheDocument();
  });

  it("adopts a later boot: the account and History the first paint could not carry", async () => {
    // The app answers its first `shell.snapshot` before its own account and
    // thread reads land, so the drawer starts on the placeholder; the app
    // pushes a fresh payload when that read names the account and the window
    // hands it here.
    window.__MUSE_BOOT__ = shell({ account: "", history: [] });
    installChannel(answer);

    render(<Shell />);
    expect(within(drawer()).getByText("Sign in")).toBeInTheDocument();
    expect(screen.getByText("No threads in the listing yet.")).toBeInTheDocument();

    act(() => {
      window.museShellBoot?.({
        pages: shell().pages,
        account: "Lotus",
        build: "build abc1234",
        history: [{ id: "s-1", text: "📌 A calmer inbox (2 unread)", current: true, primary: false }],
      });
    });

    expect(within(drawer()).getByText("Lotus")).toBeInTheDocument();
    expect(
      within(drawer()).getByRole("button", { name: "📌 A calmer inbox (2 unread)" }),
    ).toHaveAttribute("aria-current", "true");
    expect(screen.queryByText("No threads in the listing yet.")).not.toBeInTheDocument();
  });

  it("recovers a payload that landed before the drawer's hook existed", async () => {
    // The window can push the app's later read before React has installed
    // `window.museShellBoot`. That push must not be lost: the page asks its own
    // snapshot once at mount, the way every other page does.
    window.__MUSE_BOOT__ = shell({ account: "", history: [] });
    let asked = 0;
    installChannel((command) => {
      if (command !== "shell.snapshot") return answer(command);
      asked += 1;
      return {
        ok: true,
        pages: shell().pages,
        build: "build abc1234",
        account: "Lotus",
        history: [{ id: "s-1", text: "📌 A calmer inbox (2 unread)", current: true, primary: false }],
      };
    });

    render(<Shell />);
    expect(within(drawer()).getByText("Sign in")).toBeInTheDocument();

    expect(await within(drawer()).findByText("Lotus")).toBeInTheDocument();
    expect(
      within(drawer()).getByRole("button", { name: "📌 A calmer inbox (2 unread)" }),
    ).toHaveAttribute("aria-current", "true");
    expect(within(drawer()).queryByText("Sign in")).toBeNull();
    // One ask, not a poll: nothing on this side repeats it.
    expect(asked).toBe(1);
  });

  it("names a page it has no web view for instead of hiding it", async () => {
    window.__MUSE_BOOT__ = shell({
      pages: [
        { name: "chat", title: "Chat" },
        { name: "archive", title: "Archive" },
      ],
      account: "",
      history: [],
    });
    installChannel(answer);

    render(<Shell />);
    expect(within(pageList()).getByRole("button", { name: "Archive" })).toBeInTheDocument();
    expect(within(drawer()).getByText("Sign in")).toBeInTheDocument();
    expect(screen.getByText("No threads in the listing yet.")).toBeInTheDocument();

    fireEvent.click(within(pageList()).getByRole("button", { name: "Archive" }));
    expect(await screen.findByText(/This page has no web view yet/)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Archive", level: 1 })).toBeInTheDocument();
  });
});
