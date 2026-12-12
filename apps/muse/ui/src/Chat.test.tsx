// The Chat page's DOM tests: the transcript the native list built, the states
// that keep an unread thread from reading as an empty one, and -- the reason
// this page exists -- a reply that grows keeping its element.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Chat } from "./Chat";
import { installChannel } from "./testChannel";
import type { ChatRow, ChatSnapshot } from "./types";

const message = (over: Partial<ChatRow>): ChatRow => ({
  kind: "message",
  id: "m-0",
  role: "assistant",
  text: "",
  day: "",
  sent_at: null,
  attachments: [],
  options: [],
  selected: null,
  ...over,
});

const snapshot = (rows: ChatRow[], over: Partial<ChatSnapshot> = {}): ChatSnapshot => ({
  thread: "s-1",
  title: "A calmer inbox",
  account: "Muse",
  status: null,
  sending: false,
  staged: [],
  unread: 0,
  approvals: { cards: [], loaded: true, note: null },
  rows,
  loaded: true,
  error: null,
  ...over,
});

describe("the Chat web page", () => {
  // The accessibility pass: a screen reader has to know where the
  // conversation is and hear the agent's status as it changes, without the
  // growing reply being re-read on every streamed delta.
  it("exposes the transcript as a log and the agent status as a live region", async () => {
    const boot = snapshot([message({ id: "m-1", text: "hello" })], {
      status: "Muse is replying",
    });
    window.__MUSE_BOOT__ = boot;
    installChannel(() => ({ ok: true, ...boot }));

    render(<Chat />);

    const log = await screen.findByRole("log", { name: "Conversation" });
    expect(log).toHaveAttribute("aria-live", "polite");
    expect(log).toHaveAttribute("aria-relevant", "additions");
    expect(screen.getByRole("status")).toHaveTextContent("Muse is replying");
  });


  it("reads one meeting transcript per press and hides it on the next", async () => {
    const boot = snapshot([message({ id: "m-1", text: "hello" })], { thread: "chat-9" });
    window.__MUSE_BOOT__ = boot;
    const requests: Record<string, unknown>[] = [];
    const commands = installChannel(
      (cmd) =>
        cmd === "chat.transcript"
          ? {
              ok: true,
              status: "ready",
              next_cursor: 3,
              lines: [
                { cursor: 1, kind: "speech", speaker: "Ada", text: "Let's start.", at_s: 12 },
                { cursor: 2, kind: "joined", speaker: "Grace" },
              ],
            }
          : { ok: true, ...boot },
      (request) => requests.push(request),
    );

    render(<Chat />);
    fireEvent.click(screen.getByRole("button", { name: "Transcript" }));
    const panel = await screen.findByRole("region", { name: "Meeting transcript" });
    await waitFor(() => expect(panel).toHaveTextContent("Let's start."));
    expect(commands).toContain("chat.transcript");
    // The open thread's own id travels as chat_id.
    expect(requests.find((request) => request.cmd === "chat.transcript")).toMatchObject({
      chat_id: "chat-9",
    });
    expect(panel).toHaveTextContent("Grace joined");

    fireEvent.click(screen.getByRole("button", { name: "Transcript" }));
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Meeting transcript" })).toBeNull(),
    );
  });

  it("says a conversation has no meeting transcript when the list is empty", async () => {
    const boot = snapshot([message({ id: "m-1", text: "hello" })]);
    window.__MUSE_BOOT__ = boot;
    installChannel((cmd) =>
      cmd === "chat.transcript"
        ? { ok: true, status: "none", next_cursor: 0, lines: [] }
        : { ok: true, ...boot },
    );

    render(<Chat />);
    fireEvent.click(screen.getByRole("button", { name: "Transcript" }));
    await waitFor(() =>
      expect(screen.getByText("This conversation has no meeting transcript.")).toBeTruthy(),
    );
  });

  it("opens on the native transcript's rows, notices and option pills", async () => {
    const boot = snapshot([
      { ...message({}), kind: "day", id: "", day: "Today" },
      message({ id: "m-1", role: "user", text: "hi" }),
      message({ id: "m-2", text: "hello back", sent_at: "12:01" }),
      { ...message({}), kind: "notice", id: "", text: "Usage limit reached" },
      message({
        id: "m-3",
        text: "which way?",
        options: ["Left", "Right"],
        selected: "Left",
      }),
    ]);
    window.__MUSE_BOOT__ = boot;
    const commands = installChannel(() => ({ ok: true, ...boot }));

    render(<Chat />);

    expect(screen.getByText("A calmer inbox")).toBeInTheDocument();
    expect(screen.getByText("Today")).toBeInTheDocument();
    expect(screen.getByText("hi")).toBeInTheDocument();
    expect(screen.getByText("hello back")).toBeInTheDocument();
    expect(screen.getByText("12:01")).toBeInTheDocument();
    expect(screen.getByText("Usage limit reached")).toBeInTheDocument();
    // The reader's pick is marked, the other option is offered: the native
    // row's own shape.
    expect(screen.getByText(/Left/)).toHaveTextContent("✓ Left");
    expect(screen.getByText("Right")).toBeInTheDocument();
    // Three message turns; the divider and the notice are their own shapes.
    expect(document.querySelectorAll('[data-testid^="turn-"]')).toHaveLength(3);
    await waitFor(() => expect(commands).toContain("chat.snapshot"));
  });

  it("names the unread thread instead of showing an empty one", async () => {
    installChannel(() => ({ ok: true, ...snapshot([], { loaded: false }) }));

    render(<Chat />);

    expect(await screen.findByText(/No conversation has opened yet/)).toBeInTheDocument();
    expect(screen.queryByText("No messages yet.")).toBeNull();
  });

  it("says the composer's status line, so a failed send is visible here too", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      status: "Send failed (Timeout).",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Chat />);

    expect(screen.getByText("Send failed (Timeout).")).toBeInTheDocument();
  });

  it("keeps a growing reply's element and takes the new words", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-9", text: "Hel" })]);
    let reads = 0;
    installChannel(() => {
      reads += 1;
      return {
        ok: true,
        ...snapshot([
          message({
            id: "m-9",
            text: reads === 1 ? "Hel" : "Hello there, arriving in pieces.",
          }),
        ]),
      };
    });

    render(<Chat pollMs={20} />);
    const bubble = screen.getByText("Hel");

    // The poll lands the grown turn: same element, new words -- the DOM half
    // of the in-place rewrite the native transcript does.
    const grown = await screen.findByText("Hello there, arriving in pieces.");
    expect(grown).toBe(bubble);
    expect(document.querySelectorAll('[data-testid^="turn-"]')).toHaveLength(1);
    expect(reads).toBeGreaterThan(1);
  });

  it("sends through the app's own command and clears the entry", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    let sent: { text?: string } | null = null;
    installChannel(
      (cmd) => (cmd === "chat.send" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => {
        if (request.cmd === "chat.send") sent = request as unknown as { text?: string };
      },
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.change(screen.getByPlaceholderText("Message"), {
      target: { value: "  hello there  " },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    // The words leave trimmed, on the one command that mutates.
    await waitFor(() => expect(sent?.text).toBe("hello there"));
    // Accepted, so the entry clears the way a press in the app clears it.
    await waitFor(() =>
      expect(screen.getByPlaceholderText("Message")).toHaveValue(""),
    );
  });

  it("keeps the draft and says the app's sentence when a send is refused", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    installChannel((cmd) =>
      cmd === "chat.send"
        ? {
            ok: false,
            error: "Still working — your message is kept; send again in a moment.",
          }
        : { ok: true, ...snapshot([]) },
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.change(screen.getByPlaceholderText("Message"), {
      target: { value: "kept draft" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByText(/your message is kept/)).toBeInTheDocument();
    // A refused press is never a lost draft.
    expect(screen.getByPlaceholderText("Message")).toHaveValue("kept draft");
  });

  it("swaps Send for Stop while a send is in flight and posts chat.stop", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      sending: true,
    });
    let stops = 0;
    const commands = installChannel(
      (cmd) => {
        if (cmd === "chat.stop") {
          stops += 1;
          return { ok: true };
        }
        return { ok: true, ...snapshot([], { sending: true }) };
      },
    );

    render(<Chat pollMs={10_000} />);

    // The native card's swap: Stop where Send was, and no separate Send.
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(stops).toBe(1));
    expect(commands).toContain("chat.stop");
  });

  it("says the app's sentence when a stop is refused", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      sending: true,
    });
    installChannel((cmd) =>
      cmd === "chat.stop"
        ? { ok: false, error: "Sign in before stopping." }
        : { ok: true, ...snapshot([], { sending: true }) },
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));

    expect(await screen.findByText("Sign in before stopping.")).toBeInTheDocument();
  });

  it("stages a quoted turn, sends it with the draft, and clears it", async () => {
    window.__MUSE_BOOT__ = snapshot([
      message({ id: "m-1", role: "user", text: "hi" }),
      message({
        id: "m-2",
        text: "A teapot beats a kettle\nfor reasons we will not go into.",
      }),
    ]);
    let sent: { text?: string; quote?: unknown } | null = null;
    installChannel(
      (cmd) => (cmd === "chat.send" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => {
        if (request.cmd === "chat.send") sent = request as { text?: string; quote?: unknown };
      },
    );

    render(<Chat pollMs={10_000} />);

    // Reply stages the row's first line, capped and trimmed, and does not arm
    // a send by itself.
    fireEvent.click(
      screen.getByRole("button", { name: "Reply to Muse's message" }),
    );
    expect(screen.getByText(/Replying to: A teapot beats a kettle/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();

    fireEvent.change(screen.getByPlaceholderText("Message"), {
      target: { value: "because it does not scream" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() =>
      expect(sent).toMatchObject({
        text: "because it does not scream",
        quote: { id: "m-2", excerpt: "A teapot beats a kettle" },
      }),
    );
    // A send that goes takes its quote with it.
    await waitFor(() =>
      expect(screen.queryByText(/Replying to:/)).toBeNull(),
    );
  });

  it("names the turn a message answers in the transcript", async () => {
    window.__MUSE_BOOT__ = snapshot([
      message({ id: "m-1", text: "the quoted turn" }),
      message({
        id: "m-2",
        role: "user",
        text: "the answer",
        reply_to: "the quoted turn",
      }),
    ]);
    installChannel(() => ({ ok: true, ...snapshot([]) }));

    render(<Chat pollMs={10_000} />);

    expect(screen.getByText("Replying to: the quoted turn")).toBeInTheDocument();
    // An ordinary turn names nothing.
    expect(screen.getAllByText(/Replying to:/)).toHaveLength(1);
  });

  it("cancels a staged quote without sending anything", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-2", text: "quoted line" })]);
    const commands = installChannel(() => ({ ok: true, ...snapshot([]) }));

    render(<Chat pollMs={10_000} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Reply to Muse's message" }),
    );
    expect(screen.getByText(/Replying to: quoted line/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Cancel reply" }));
    expect(screen.queryByText(/Replying to:/)).toBeNull();
    // Cancel is local: no command, no send.
    expect(commands).not.toContain("chat.send");
  });

  it("stages a picked picture through the app and drops it by name", async () => {
    const boot = snapshot([message({ id: "m-1", text: "hi" })], {
      staged: [{ name: "pasted-1.png", width: 10, height: 20, bytes: 33 }],
    });
    window.__MUSE_BOOT__ = boot;
    let dropped: string | undefined;
    const seenRequests: Record<string, unknown>[] = [];
    const commands = installChannel(
      // The chip stays staged across the paste, as the app's would.
      (cmd) =>
        cmd === "chat.unstage" || cmd === "chat.attach_blob"
          ? { ok: true }
          : { ok: true, ...boot },
      (request) => {
        seenRequests.push(request);
        if (request.cmd === "chat.unstage") dropped = request.name as string;
      },
    );

    render(<Chat pollMs={10_000} />);

    // The chip names the app's own staged picture, in the native chip's words.
    expect(screen.getByText(/pasted-1\.png/)).toBeInTheDocument();
    expect(screen.getByText("10 × 20 · 33 bytes")).toBeInTheDocument();

    // The `+` opens the picker; the bytes the picker hands over are staged
    // by the app, unnamed, exactly like a paste.
    const attach = screen.getByRole("button", { name: "Attach images" });
    fireEvent.click(attach);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]');
    expect(input).not.toBeNull();
    const png = atob(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    );
    const file = new File(
      [Uint8Array.from(png, (char) => char.charCodeAt(0))],
      "shot.png",
      { type: "image/png" },
    );
    fireEvent.change(input!, { target: { files: [file] } });
    await waitFor(() =>
      expect(seenRequests.some((request) => request.cmd === "chat.attach_blob")).toBe(true),
    );
    const ask = seenRequests.find((request) => request.cmd === "chat.attach_blob");
    expect((ask?.data_b64 as string | undefined)?.length ?? 0).toBeGreaterThan(20);

    // The chip's × drops that one picture, by name.
    fireEvent.click(screen.getByRole("button", { name: "Drop pasted-1.png" }));
    await waitFor(() => expect(dropped).toBe("pasted-1.png"));
  });

  it("stages one picked picture per pick, and not two while one is in flight", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    const commands = installChannel(
      (cmd) => (cmd === "chat.attach_blob" ? { ok: true } : { ok: true, ...snapshot([]) }),
      undefined,
      60,
    );
    const png = atob(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    );
    const file = () =>
      new File(
        [Uint8Array.from(png, (char) => char.charCodeAt(0))],
        "shot.png",
        { type: "image/png" },
      );

    render(<Chat pollMs={10_000} />);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    const attach = screen.getByRole("button", { name: "Attach images" });

    fireEvent.change(input, { target: { files: [file()] } });
    // The app has not answered yet: the `+` is claimed, so a second pick is
    // not a second staging.
    expect(attach).toBeDisabled();
    fireEvent.change(input, { target: { files: [file()] } });
    await waitFor(() =>
      expect(commands.filter((cmd) => cmd === "chat.attach_blob")).toHaveLength(1),
    );
    // The answer lands and the `+` comes back, ready for the next picture.
    await waitFor(() => expect(attach).toBeEnabled());
    fireEvent.change(input, { target: { files: [file()] } });
    await waitFor(() =>
      expect(commands.filter((cmd) => cmd === "chat.attach_blob")).toHaveLength(2),
    );
  });

  it("refuses a file over the picture limit before it rides", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    const commands = installChannel(() => ({ ok: true, ...snapshot([]) }));

    render(<Chat pollMs={10_000} />);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    const oversized = new File([new Uint8Array(9 * 1024 * 1024)], "big.png", {
      type: "image/png",
    });
    fireEvent.change(input, { target: { files: [oversized] } });
    await waitFor(() =>
      expect(screen.getByText(/big.png is over the 8 MB picture limit/)).toBeInTheDocument(),
    );
    expect(commands).not.toContain("chat.attach_blob");
  });

  it("stages an image dropped onto the chat, and ignores a files-less drop", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    let picked: { name?: string } | null = null;
    const commands = installChannel(
      (cmd) => (cmd === "chat.attach_blob" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => {
        if (request.cmd === "chat.attach_blob") picked = request as { name?: string };
      },
    );
    const png = atob(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    );
    const file = new File(
      [Uint8Array.from(png, (char) => char.charCodeAt(0))],
      "drop.png",
      { type: "image/png" },
    );

    render(<Chat pollMs={10_000} />);
    const page = document.querySelector(".chat-page")!;
    fireEvent.drop(page, { dataTransfer: { files: [file] } });
    await waitFor(() => expect(picked?.name).toBe("drop.png"));
    fireEvent.drop(page, { dataTransfer: { files: [] } });
    expect(commands.filter((cmd) => cmd === "chat.attach_blob")).toHaveLength(1);
  });

  it("sends a suggested reply when it is pressed and leaves the draft alone", async () => {
    window.__MUSE_BOOT__ = snapshot([
      message({ id: "m-1", text: "Pick one", options: ["Go on", "Tell me more"] }),
    ]);
    let sent: { text?: string } | null = null;
    installChannel(
      (cmd) => (cmd === "chat.send" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => {
        if (request.cmd === "chat.send") sent = request as { text?: string };
      },
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.change(screen.getByPlaceholderText("Message"), {
      target: { value: "my draft words" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Go on" }));
    await waitFor(() => expect(sent?.text).toBe("Go on"));
    // The option answered the assistant; the reader's own draft is untouched.
    expect(
      (screen.getByPlaceholderText("Message") as HTMLTextAreaElement).value,
    ).toBe("my draft words");
  });

  it("renders the web's message formatting and never message HTML", async () => {
    window.__MUSE_BOOT__ = snapshot([
      message({
        id: "m-1",
        text: "### Plan\n\n- **bold** step\n- `code` step\n\n1. numbered\n\n```js\nconst x = 1;\n```\n\nPlain *italic* and <script>alert(1)</script> stay literal.",
      }),
    ]);
    installChannel(() => ({ ok: true, ...snapshot([]) }));

    const { container } = render(<Chat pollMs={10_000} />);
    // Headings read as bold titles.
    expect(container.querySelector(".chat-bubble .chat-heading")?.textContent).toBe("Plan");
    // Bullets become a list; bold and inline code survive inside them.
    const items = container.querySelectorAll(".chat-bubble .chat-list li");
    expect(items).toHaveLength(3);
    expect(items[0].querySelector("strong")?.textContent).toBe("bold");
    expect(items[1].querySelector(".chat-code-inline")?.textContent).toBe("code");
    // A fenced block is a code block, not a paragraph.
    expect(container.querySelector(".chat-bubble .chat-code")?.textContent).toContain(
      "const x = 1;",
    );
    // Italic renders, and angle brackets are text, never elements.
    expect(container.querySelector(".chat-bubble em")?.textContent).toBe("italic");
    expect(container.querySelector("script")).toBeNull();
    expect(container.textContent).toContain("<script>alert(1)</script>");
  });

  it("hands a renamed non-image over unchanged: bytes, never the name, decide", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    const seen: Record<string, unknown>[] = [];
    installChannel(
      (cmd) => (cmd === "chat.attach_blob" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => seen.push(request),
    );

    render(<Chat pollMs={10_000} />);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    // A text file wears a .png name and an image type: the page still rides
    // it, unnamed wrinkles and all -- the app's magic-byte read decides.
    const renamed = new File([new TextEncoder().encode("hello world")], "secret.png", {
      type: "image/png",
    });
    fireEvent.change(input, { target: { files: [renamed] } });
    await waitFor(() =>
      expect(seen.some((request) => request.cmd === "chat.attach_blob")).toBe(true),
    );
    const ask = seen.find((request) => request.cmd === "chat.attach_blob");
    expect(ask?.name).toBe("secret.png");
    expect(ask?.data_b64).toBe("aGVsbG8gd29ybGQ=");
  });

  it("re-asks its snapshot on the app's nudge and takes the hook away on close", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    const commands = installChannel(() => ({ ok: true, ...snapshot([]) }));

    const { unmount } = render(<Chat pollMs={60_000} />);
    // The app's cache-write nudge names this hook; the page answers by
    // asking again -- no poll tick, no guessed interval.
    await waitFor(() => expect(typeof window.museChatReady).toBe("function"));
    const before = commands.filter((command) => command === "chat.snapshot").length;
    act(() => window.museChatReady?.());
    await waitFor(() =>
      expect(commands.filter((command) => command === "chat.snapshot").length).toBeGreaterThan(
        before,
      ),
    );
    // A closed window stops answering nudges.
    unmount();
    expect(window.museChatReady).toBeUndefined();
  });

  it("does not offer the picker while a send is in flight", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      sending: true,
    });
    const commands = installChannel(() => ({ ok: true, ...snapshot([], { sending: true }) }));

    render(<Chat pollMs={10_000} />);
    const attach = screen.getByRole("button", {
      name: "Attach images",
    });

    // The app refuses a pick mid-send, so the press is not offered rather
    // than sent and dropped.
    expect(attach).toBeDisabled();
    fireEvent.click(attach);
    expect(commands).not.toContain("chat.attach_blob");
  });

  it("posts one drop per press, by name, and holds the chips while it lands", async () => {
    window.__MUSE_BOOT__ = snapshot([], {
      staged: [
        { name: "a.png", width: 1, height: 1, bytes: 1 },
        { name: "b.png", width: 2, height: 2, bytes: 2 },
      ],
    });
    const dropped: string[] = [];
    const commands = installChannel(
      (cmd) => (cmd === "chat.unstage" ? { ok: true } : { ok: true, ...window.__MUSE_BOOT__ }),
      (request) => {
        if (request.cmd === "chat.unstage") dropped.push(request.name as string);
      },
      60,
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.click(screen.getByRole("button", { name: "Drop a.png" }));

    // One press, one name, and no second drop while it is unanswered.
    expect(dropped).toEqual(["a.png"]);
    fireEvent.click(screen.getByRole("button", { name: "Drop b.png" }));
    expect(dropped).toEqual(["a.png"]);
    expect(commands.filter((cmd) => cmd === "chat.unstage")).toHaveLength(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Drop b.png" })).toBeEnabled(),
    );
  });

  it("posts one stop per press, and a later press still stops", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      sending: true,
    });
    const commands = installChannel(
      (cmd) => (cmd === "chat.stop" ? { ok: true } : { ok: true, ...snapshot([], { sending: true }) }),
      undefined,
      60,
    );

    render(<Chat pollMs={10_000} />);
    const stop = screen.getByRole("button", { name: "Stop" });

    // A double press is one cancel, not two.
    fireEvent.click(stop);
    expect(stop).toBeDisabled();
    fireEvent.click(stop);
    expect(commands.filter((cmd) => cmd === "chat.stop")).toHaveLength(1);

    // The app answered: a new press is a new stop, as on the native card.
    await waitFor(() => expect(stop).toBeEnabled());
    fireEvent.click(stop);
    await waitFor(() =>
      expect(commands.filter((cmd) => cmd === "chat.stop")).toHaveLength(2),
    );
  });

  it("posts one approvals read per press", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })]);
    const commands = installChannel(
      (cmd) =>
        cmd === "chat.approvals.refresh" ? { ok: true } : { ok: true, ...snapshot([]) },
      undefined,
      60,
    );

    render(<Chat pollMs={10_000} />);
    const check = screen.getByRole("button", { name: "Check approvals" });

    fireEvent.click(check);
    expect(check).toBeDisabled();
    fireEvent.click(check);
    expect(commands.filter((cmd) => cmd === "chat.approvals.refresh")).toHaveLength(1);
    await waitFor(() => expect(check).toBeEnabled());
  });

  it("types into the app's own draft, so both surfaces share one", async () => {
    let current = "dictated words";
    window.__MUSE_BOOT__ = snapshot([], {
      composer: { draft: current, dictating: false },
    });
    const commands = installChannel(
      () => ({ ok: true, ...snapshot([], { composer: { draft: current, dictating: false } }) }),
      (request) => {
        if (request.cmd === "chat.draft") {
          current = String((request as { text?: string }).text ?? "");
        }
      },
    );

    render(<Chat pollMs={10_000} />);
    const box = screen.getByLabelText("Message") as HTMLTextAreaElement;

    // The window's draft is this box: words dictated into the app are already
    // here, before this page typed anything.
    await waitFor(() => expect(box.value).toBe("dictated words"));

    // A keystroke here writes the app's draft, and the echo of the poll does not
    // overwrite what the reader typed. The write waits for a pause in the
    // typing, so the box answers at once and the command follows.
    fireEvent.change(box, { target: { value: "typed here" } });
    expect(box.value).toBe("typed here");
    await waitFor(() => expect(commands).toContain("chat.draft"));
    expect(current).toBe("typed here");
  });

  it("coalesces a burst of typing into one draft write", async () => {
    let current = "";
    const writes: string[] = [];
    window.__MUSE_BOOT__ = snapshot([], { composer: { draft: current, dictating: false } });
    const commands = installChannel(
      () => ({ ok: true, ...snapshot([], { composer: { draft: current, dictating: false } }) }),
      (request) => {
        if (request.cmd === "chat.draft") {
          current = String((request as { text?: string }).text ?? "");
          writes.push(current);
        }
      },
    );

    render(<Chat pollMs={10_000} />);
    const box = screen.getByLabelText("Message") as HTMLTextAreaElement;

    // Six keystrokes inside one pause: the app hears the last of them once.
    for (const value of ["h", "he", "hel", "hell", "hello", "hello!"]) {
      fireEvent.change(box, { target: { value } });
    }
    expect(box.value).toBe("hello!");
    await waitFor(() => expect(writes.length).toBeGreaterThan(0));
    expect(writes).toEqual(["hello!"]);
    expect(commands.filter((cmd) => cmd === "chat.draft")).toHaveLength(1);
  });

  it("lets a dictation's words win over typing the page has not sent yet", async () => {
    let current = "";
    const writes: string[] = [];
    window.__MUSE_BOOT__ = snapshot([], { composer: { draft: current, dictating: false } });
    installChannel(
      (cmd) => {
        if (cmd === "chat.dictate") {
          // The take lands as the app's draft while the reader is still typing.
          current = "the words the app heard";
          return { ok: true };
        }
        return { ok: true, ...snapshot([], { composer: { draft: current, dictating: false } }) };
      },
      (request) => {
        if (request.cmd === "chat.draft") {
          current = String((request as { text?: string }).text ?? "");
          writes.push(current);
        }
      },
      10,
    );

    render(<Chat pollMs={10_000} />);
    const box = screen.getByLabelText("Message") as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "typed but unsent" } });

    // The mic press re-reads the snapshot, which carries the dictation.
    fireEvent.click(screen.getByRole("button", { name: "Dictate" }));
    await waitFor(() => expect(box.value).toBe("the words the app heard"));

    // The page's unsent words are dropped, not written afterwards over the
    // dictation: the box, the entry and the app all hold the same draft.
    expect(writes).toEqual([]);
  });

  it("presses the app's own mic and reads the take's state from the app", async () => {
    let dictating = false;
    window.__MUSE_BOOT__ = snapshot([], { composer: { draft: "", dictating } });
    const commands = installChannel(
      (cmd) => {
        if (cmd === "chat.dictate") {
          dictating = !dictating;
          return { ok: true };
        }
        return { ok: true, ...snapshot([], { composer: { draft: "", dictating } }) };
      },
      undefined,
      10,
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.click(screen.getByRole("button", { name: "Dictate" }));

    // The take's state is the app's: the mic reads Stop only because the app
    // says a take is running.
    expect(
      await screen.findByRole("button", { name: "Stop dictation" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Stop dictation" }));
    await waitFor(() =>
      expect(commands.filter((cmd) => cmd === "chat.dictate")).toHaveLength(2),
    );
    expect(await screen.findByRole("button", { name: "Dictate" })).toBeInTheDocument();
  });

  it("deletes through the app's own press, one press per answer, on the app's label", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      turn: { delete_label: "Delete turn", armed: false },
    });
    let replies = 0;
    const commands = installChannel(
      (cmd) => {
        if (cmd === "chat.delete") return { ok: true };
        // The first snapshot offers the press; the one after the delete no
        // longer carries the turn, which is how a turn leaves this page.
        replies += 1;
        return replies < 2
          ? { ok: true, ...snapshot([message({ id: "m-1", text: "hi" })], {
              turn: { delete_label: "Delete turn", armed: false },
            }) }
          : { ok: true, ...snapshot([], { turn: { delete_label: "Delete turn", armed: false } }) };
      },
      undefined,
      60,
    );

    render(<Chat pollMs={10_000} />);

    // The destructive press lives in the header's turn menu, not on the page:
    // it is not there until the menu is opened.
    expect(screen.queryByRole("button", { name: "Delete turn" })).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Turn options" }));
    const menu = screen.getByRole("group", { name: "Turn options" });
    const press = within(menu).getByRole("button", { name: "Delete turn" });

    // One press, one write: the second press of a double click is not a
    // second delete.
    fireEvent.click(press);
    expect(press).toBeDisabled();
    fireEvent.click(press);
    expect(commands.filter((cmd) => cmd === "chat.delete")).toHaveLength(1);

    // The app's answer lands and the row the app no longer carries is gone.
    await waitFor(() => expect(press).toBeEnabled());
    await waitFor(() => expect(screen.queryByText("hi")).not.toBeInTheDocument());
  });

  it("prints the app's armed label and its refusal sentence, and keeps the turn", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], {
      turn: { delete_label: "Confirm delete turn", armed: true },
    });
    const armed = snapshot([message({ id: "m-1", text: "hi" })], {
      turn: { delete_label: "Confirm delete turn", armed: true },
    });
    installChannel(
      (cmd) =>
        cmd === "chat.delete"
          ? { ok: false, error: "Another send is already in flight." }
          : { ok: true, ...armed },
      undefined,
      10,
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.click(await screen.findByRole("button", { name: "Turn options" }));
    const menu = screen.getByRole("group", { name: "Turn options" });

    // The label is the app's: a page that said "Delete turn" here would invite
    // the press that only re-arms. The armed press is also marked destructive
    // and says what it costs.
    const press = within(menu).getByRole("button", { name: "Confirm delete turn" });
    expect(
      within(menu).getByText("This deletes the latest turn and cannot be undone."),
    ).toBeInTheDocument();
    fireEvent.click(press);

    expect(await screen.findByText("Another send is already in flight.")).toBeInTheDocument();
    // Nothing was deleted on this page's say-so: the turn is still there, and
    // so is the confirmation -- a refusal deleted nothing, so the app keeps the
    // arming and the page must not quietly drop it to "Delete turn".
    expect(screen.getByText("hi")).toBeInTheDocument();
    expect(
      within(menu).getByRole("button", { name: "Confirm delete turn" }),
    ).toBeInTheDocument();
  });

  it("decides one card at a time and posts nothing for a second card's press", async () => {
    window.__MUSE_BOOT__ = snapshot([], {
      approvals: {
        loaded: true,
        note: null,
        cards: [
          {
            id: "a-1",
            headline: "Reach example.com",
            summary: "",
            details: ["Host: example.com"],
            choices: [{ word: "deny", label: "Deny" }],
          },
          {
            id: "a-2",
            headline: "Reach example.org",
            summary: "",
            details: ["Host: example.org"],
            choices: [{ word: "deny", label: "Deny" }],
          },
        ],
      },
    });
    const decided: string[] = [];
    const commands = installChannel(
      (cmd) => (cmd === "chat.decide" ? { ok: true } : { ok: true, ...window.__MUSE_BOOT__ }),
      (request) => {
        if (request.cmd === "chat.decide") decided.push(request.approval_id as string);
      },
      60,
    );

    render(<Chat pollMs={10_000} />);
    const deny = screen.getAllByRole("button", { name: "Deny" });

    fireEvent.click(deny[0]);
    // Both cards are held while the one decision is unanswered: one press, one
    // decision, and no second card racing the first.
    expect(deny[0]).toBeDisabled();
    expect(deny[1]).toBeDisabled();
    fireEvent.click(deny[1]);
    expect(decided).toEqual(["a-1"]);
    expect(commands.filter((cmd) => cmd === "chat.decide")).toHaveLength(1);
  });

  it("arms Send for a staged picture alone and sends with no words", async () => {
    window.__MUSE_BOOT__ = snapshot([], {
      staged: [{ name: "pasted-2.png", width: 4, height: 5, bytes: 7 }],
    });
    let sent: { text?: string } | null = null;
    installChannel(
      (cmd) => (cmd === "chat.send" ? { ok: true } : { ok: true, ...snapshot([]) }),
      (request) => {
        if (request.cmd === "chat.send") sent = request as { text?: string };
      },
    );

    render(<Chat pollMs={10_000} />);

    // A picture alone sends, exactly as the app's own card allows.
    const send = screen.getByRole("button", { name: "Send" });
    expect(send).toBeEnabled();
    fireEvent.click(send);
    await waitFor(() => {
      expect(sent).not.toBeNull();
      expect(sent?.text).toBe("");
    });
  });

  it("shows the pending approvals and decides one through the app", async () => {
    window.__MUSE_BOOT__ = snapshot([], {
      approvals: {
        loaded: true,
        note: null,
        cards: [
          {
            id: "a-1",
            headline: "Reach example.com",
            summary: "The agent wants to fetch a page.",
            details: ["Host: example.com"],
            choices: [
              { word: "allow_once", label: "Allow once" },
              { word: "deny", label: "Deny" },
            ],
          },
        ],
      },
    });
    let decided: { approval_id?: string; decision?: string } | null = null;
    const commands = installChannel(
      (cmd) =>
        cmd === "chat.decide" || cmd === "chat.approvals.refresh"
          ? { ok: true }
          : { ok: true, ...snapshot([]) },
      (request) => {
        if (request.cmd === "chat.decide") {
          decided = request as { approval_id?: string; decision?: string };
        }
      },
    );

    render(<Chat pollMs={10_000} />);

    expect(screen.getByText("Reach example.com")).toBeInTheDocument();
    expect(screen.getByText("Host: example.com")).toBeInTheDocument();

    // One press, one decision, with the service's own word and the card's id --
    // and the channel's own `id` left alone, or the reply would never match.
    fireEvent.click(screen.getByRole("button", { name: "Deny" }));
    await waitFor(() =>
      expect(decided).toMatchObject({ approval_id: "a-1", decision: "deny" }),
    );

    // "Check approvals" is the panel's own read.
    fireEvent.click(screen.getByRole("button", { name: "Check approvals" }));
    await waitFor(() => expect(commands).toContain("chat.approvals.refresh"));
  });

  it("keeps the card and says why when the app drops a decision press", async () => {
    const boot = snapshot([], {
      approvals: {
        loaded: true,
        note: null,
        cards: [
          {
            id: "a-1",
            headline: "Reach example.com",
            summary: "The agent wants to fetch a page.",
            details: ["Host: example.com"],
            choices: [{ word: "deny", label: "Deny" }],
          },
        ],
      },
    });
    window.__MUSE_BOOT__ = boot;
    installChannel((cmd) =>
      cmd === "chat.decide"
        ? {
            ok: false,
            error:
              "The approvals panel is still finishing the last press; try again in a moment.",
          }
        : { ok: true, ...boot },
    );

    render(<Chat pollMs={10_000} />);
    fireEvent.click(screen.getByRole("button", { name: "Deny" }));

    // The app's own sentence, beside the card that is still waiting on the
    // reader -- not an assumption that the press decided anything.
    const panel = screen.getByLabelText("Approvals");
    expect(
      await within(panel).findByText(/still finishing the last press/),
    ).toBeInTheDocument();
    expect(within(panel).getByText("Reach example.com")).toBeInTheDocument();
    expect(screen.queryByText(/^Decided/)).toBeNull();
  });

  it("says the panel's unlinked sentence instead of an empty list", async () => {
    window.__MUSE_BOOT__ = snapshot([], {
      approvals: { cards: [], loaded: true, note: "Link your account first." },
    });
    installChannel(() => ({ ok: true, ...snapshot([]) }));

    render(<Chat pollMs={10_000} />);

    expect(screen.getByText("Link your account first.")).toBeInTheDocument();
    expect(screen.queryByText("No pending approvals.")).toBeNull();
    expect(screen.queryByText("No approvals read yet.")).toBeNull();
  });

  it("badges the open thread with the listing's unread count", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "hi" })], { unread: 3 });
    installChannel(() => ({ ok: true, ...snapshot([]) }));

    render(<Chat pollMs={10_000} />);

    expect(screen.getByLabelText("3 unread")).toHaveTextContent("3");
  });

  // The composer's model picker, the gap the port had left behind: the pill
  // names what the app holds, its listing opens, and a pick goes back through
  // `chat.model` -- so the page shows the app's selection, never its own.
  it("names the app's model and sends a pick back through chat.model", async () => {
    const first = snapshot([message({ id: "m-1", text: "hi" })], {
      model: {
        selected: "auto/auto",
        display_name: "Auto",
        available: [
          { id: "auto/auto", display_name: "Auto" },
          { id: "muse/thinking", display_name: "Thinking" },
        ],
        loaded: true,
      },
    });
    window.__MUSE_BOOT__ = first;
    let current = first;
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (cmd) => {
        if (cmd === "chat.model") {
          current = snapshot([], {
            model: {
              selected: "muse/thinking",
              display_name: "Thinking",
              available: [
                { id: "auto/auto", display_name: "Auto" },
                { id: "muse/thinking", display_name: "Thinking" },
              ],
              loaded: true,
            },
          });
        }
        return { ok: true, ...current };
      },
      (request) => seen.push(request),
    );

    render(<Chat pollMs={10_000} />);

    const pill = screen.getByRole("button", { name: "Thinking mode" });
    expect(pill).toHaveTextContent("Auto");
    expect(pill).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(pill);
    const menu = await screen.findByRole("group", { name: "Thinking mode" });
    // The listing, with the held selection marked.
    expect(within(menu).getByRole("button", { name: /Auto ✓/ })).toBeInTheDocument();

    fireEvent.click(within(menu).getByRole("button", { name: "Thinking" }));
    await waitFor(() => expect(commands).toContain("chat.model"));
    const pick = seen.find((request) => request.cmd === "chat.model");
    expect(pick?.model).toBe("muse/thinking");
    // The pill shows what the app answered with, on the next snapshot.
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Thinking mode" })).toHaveTextContent(
        "Thinking",
      ),
    );
  });

  // The composer is not the only place the running state shows: the web puts
  // a bubble with dots where the reply will land, and the app's own `sending`
  // flag drives it, so it leaves when the turn lands.
  it("shows a replying bubble while the app has a send in flight", async () => {
    const boot = snapshot([message({ id: "m-1", role: "user", text: "hi" })], {
      sending: true,
    });
    window.__MUSE_BOOT__ = boot;
    let current = boot;
    installChannel(() => ({ ok: true, ...current }));

    render(<Chat pollMs={10_000} />);

    expect(await screen.findByText("Muse is replying…")).toBeInTheDocument();
    expect(document.querySelectorAll(".chat-pending")).toHaveLength(1);

    // The turn lands and the app lowers its flag: the bubble goes with it.
    current = snapshot([...boot.rows, message({ id: "m-2", text: "hello back" })], {
      sending: false,
    });
    await act(async () => {
      (window as unknown as { museChatReady?: () => void }).museChatReady?.();
    });
    await waitFor(() =>
      expect(screen.queryByText("Muse is replying…")).not.toBeInTheDocument(),
    );
    expect(document.querySelectorAll(".chat-pending")).toHaveLength(0);
  });

  // The Freebuff handoff lives beside the model pill, because switching to
  // Freebuff happens at the composer: one press sends one `freebuff.open`, the
  // page paints the app's own sentence, and the Muse model is left alone.
  it("hands the Freebuff pill to the app and paints its sentence", async () => {
    const boot = snapshot([message({ id: "m-1", text: "hello" })]);
    window.__MUSE_BOOT__ = boot;
    const commands = installChannel((command) =>
      command === "freebuff.open"
        ? { ok: true, where: "browser", sentence: "Opened freebuff.com/chat in your browser." }
        : { ok: true, ...boot },
    );

    render(<Chat pollMs={10_000} />);

    // Beside the model pill, not inside its listing: the picker is still
    // there and is the Muse picker.
    expect(screen.getByRole("button", { name: "Thinking mode" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Freebuff" }));

    expect(
      await screen.findByText("Opened freebuff.com/chat in your browser."),
    ).toBeInTheDocument();
    expect(commands.filter((seen) => seen === "freebuff.open")).toHaveLength(1);
    expect(commands).not.toContain("chat.model");
  });

  it("reports a failed snapshot and keeps the rows already on screen", async () => {
    window.__MUSE_BOOT__ = snapshot([message({ id: "m-1", text: "held" })]);
    installChannel(() => ({ ok: false, error: "no account link in this app" }));

    render(<Chat />);

    expect(
      await screen.findByText("Command failed: no account link in this app"),
    ).toBeInTheDocument();
    expect(screen.getByText("held")).toBeInTheDocument();
  });
});
