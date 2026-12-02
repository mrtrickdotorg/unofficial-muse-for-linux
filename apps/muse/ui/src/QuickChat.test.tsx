// Quick Chat's gate: the shell's compact compose surface, driven through the
// same channel the app speaks. It sends through the app's own `chat.send` and
// paints the transcript it streams back, refuses in words, and dismisses.
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Shell } from "./Shell";
import { QuickChat } from "./QuickChat";
import { installChannel } from "./testChannel";
import type { ChatSnapshot, ShellSnapshot } from "./types";

const shell = (): ShellSnapshot & { page: "shell" } => ({
  page: "shell",
  pages: [
    { name: "chat", title: "Chat" },
    { name: "settings", title: "Settings" },
  ],
  account: "Muse",
  build: "build abc1234",
  history: [],
});

const chat = (over: Partial<ChatSnapshot> = {}): ChatSnapshot => ({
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
  ...over,
});

const settings = {
  link: { linked: true, interpreter: "/tmp/python", session_folder: "/tmp/session" },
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

const answer = (command: string) => {
  if (command === "chat.snapshot") return { ok: true, ...chat() };
  if (command === "settings.snapshot") return { ok: true, ...settings };
  if (command === "shell.snapshot") return { ok: true, ...shell() };
  if (command === "history.snapshot") return { ok: true, rows: [] };
  return { ok: true };
};

const openSurface = () => screen.getByRole("button", { name: "Quick chat" });
const panel = () => screen.getByRole("region", { name: "Quick chat" });

describe("quick chat", () => {
  it("opens over any page and paints the app's own transcript", async () => {
    window.__MUSE_BOOT__ = shell();
    const commands = installChannel(answer);

    render(<Shell />);
    // A page that is not Chat: the surface is still one press away.
    fireEvent.click(
      within(screen.getByRole("navigation", { name: "Page list" })).getByRole("button", {
        name: "Settings",
      }),
    );
    await screen.findByRole("heading", { name: "Settings", level: 1 });

    fireEvent.click(openSurface());

    expect(panel()).toBeInTheDocument();
    await waitFor(() => expect(commands).toContain("chat.snapshot"));
    // The reply is the held transcript's newest assistant turn, verbatim.
    expect(await screen.findByText("hello from the shell")).toBeInTheDocument();
  });

  it("sends through the app's own send and paints the reply it streams back", async () => {
    let sent: unknown = null;
    let held = chat({ rows: [], sending: true });
    const commands = installChannel(
      (command) =>
        command === "chat.send" ? { ok: true } : { ok: true, ...held },
      (request) => {
        if (request.cmd === "chat.send") sent = request.text;
      },
    );

    render(<QuickChat />);
    fireEvent.click(openSurface());
    // The app says a stream is open: the surface says so, it does not guess.
    expect(await screen.findByText("Muse is replying…")).toBeInTheDocument();

    // The transcript grows the way a streamed reply does -- a new turn in the
    // held rows -- before the send lands.
    held = chat({
      rows: [
        {
          kind: "message",
          id: "m-2",
          role: "assistant",
          text: "It ships tomorrow afternoon.",
          day: "",
          sent_at: null,
          attachments: [],
          options: [],
          selected: null,
        },
      ],
    });

    fireEvent.change(screen.getByLabelText("Quick message"), {
      target: { value: "Ship it?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() => expect(commands).toContain("chat.send"));
    expect(sent).toBe("Ship it?");
    expect(screen.getByLabelText("Quick message")).toHaveValue("");

    // The reply the surface paints is the transcript the chat page follows --
    // read back with `chat.snapshot` after the send, never the send's answer.
    expect(await screen.findByText("It ships tomorrow afternoon.")).toBeInTheDocument();
  });

  it("prints the app's refusal and keeps the words typed", async () => {
    installChannel((command) =>
      command === "chat.send"
        ? { ok: false, error: "Sign in before sending." }
        : { ok: true, ...chat() },
    );

    render(<QuickChat />);
    fireEvent.click(openSurface());
    fireEvent.change(screen.getByLabelText("Quick message"), {
      target: { value: "Ship it?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByText("Sign in before sending.")).toBeInTheDocument();
    // A refusal never empties the entry and never claims a reply.
    expect(screen.getByLabelText("Quick message")).toHaveValue("Ship it?");
    expect(screen.queryByText("It ships tomorrow afternoon.")).not.toBeInTheDocument();
  });

  it("sends nothing for a blank press", async () => {
    const commands = installChannel(answer);

    render(<QuickChat />);
    fireEvent.click(openSurface());
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByText("Type a message first.")).toBeInTheDocument();
    expect(commands).not.toContain("chat.send");
  });

  it("closes on its own button and on Escape, leaving the page underneath", async () => {
    installChannel(answer);

    render(<QuickChat />);
    fireEvent.click(openSurface());
    expect(panel()).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Close quick chat" }));
    expect(screen.queryByRole("region", { name: "Quick chat" })).not.toBeInTheDocument();
    // The launcher stays: the surface is one press away again.
    expect(openSurface()).toBeInTheDocument();

    fireEvent.click(openSurface());
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Quick chat" })).not.toBeInTheDocument();
  });

  it("opens from the keyboard wherever the reader is", async () => {
    installChannel(answer);

    render(<QuickChat />);
    fireEvent.keyDown(window, { key: " ", code: "Space", ctrlKey: true, shiftKey: true });

    expect(panel()).toBeInTheDocument();
    fireEvent.keyDown(window, { key: " ", code: "Space", ctrlKey: true, shiftKey: true });
    expect(screen.queryByRole("region", { name: "Quick chat" })).not.toBeInTheDocument();
  });
});
