// The Mail page's gate: the inbox read, the staged send, and the honest
// failure cases -- against the same channel the app speaks.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Mail } from "./Mail";
import { installChannel } from "./testChannel";
import type { MailSnapshot } from "./types";

const boot = (overrides: Partial<MailSnapshot> = {}): MailSnapshot & { page: "mail" } => ({
  page: "mail",
  host: "",
  port: 993,
  username: "",
  linked: false,
  rows: [],
  inbox: "",
  loaded: false,
  busy: false,
  error: null,
  staged: null,
  sent: null,
  sentence:
    "No mailbox linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down.",
  ...overrides,
});

const message = {
  from: "Ada <ada@example.test>",
  subject: "Update from the coast",
  date: "Mon, 30 Nov 2026 09:12:00 +0000",
  uid: 42,
};

const type = (label: string, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } });

const sheet = () => {
  type("IMAP server", "imap.example.test");
  type("User name", "reader");
  type("Password", "s3cret-pass");
};

describe("the Mail web page", () => {
  it("re-reads the inbox from the session's own link, with no sheet", async () => {
    window.__MUSE_BOOT__ = boot({ linked: true, loaded: true, inbox: "INBOX" });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "mail.refresh"
          ? {
              ok: true,
              ...boot({
                linked: true,
                loaded: true,
                inbox: "INBOX",
                rows: [message],
                sentence: "1 message(s) in INBOX.",
              }),
            }
          : { ok: true, ...boot({ linked: true, loaded: true, inbox: "INBOX" }) },
      (request) => requests.push(request),
    );

    render(<Mail />);
    fireEvent.click(screen.getByRole("button", { name: "Read again" }));

    await waitFor(() => expect(screen.getByText("Update from the coast")).toBeInTheDocument());
    // `mail.read` is one message's body, so the listing's refresh is its own op.
    expect(requests[requests.length - 1]?.cmd).toBe("mail.refresh");
  });

  it("connects with the typed sheet and paints the inbox it read", async () => {
    window.__MUSE_BOOT__ = boot();
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "mail.connect"
          ? {
              ok: true,
              ...boot({
                host: "imap.example.test",
                username: "reader",
                linked: true,
                loaded: true,
                inbox: "INBOX",
                rows: [message],
                sentence: "1 message(s) in INBOX.",
              }),
            }
          : { ok: true, ...boot() },
      (request) => requests.push(request),
    );

    render(<Mail />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() => expect(screen.getByText("Update from the coast")).toBeInTheDocument());
    expect(document.querySelectorAll(".mail-row")).toHaveLength(1);
    expect(screen.getByText("1 message(s) in INBOX.")).toBeInTheDocument();
    expect(requests.find((request) => request.cmd === "mail.connect")).toMatchObject({
      host: "imap.example.test",
      port: "993",
      username: "reader",
      password: "s3cret-pass",
    });
    expect((screen.getByLabelText("Password") as HTMLInputElement).value).toBe("");
  });

  it("says the mailbox is unlinked instead of showing an empty inbox", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands = installChannel(() => ({ ok: true, ...boot() }));

    render(<Mail />);

    await waitFor(() => expect(screen.getAllByText(/No mailbox linked yet/).length).toBeGreaterThan(0));
    expect(commands).toContain("mail.snapshot");
    expect(document.querySelectorAll(".mail-row")).toHaveLength(0);
    expect(screen.queryByText("The inbox is empty.")).toBeNull();
  });

  it("surfaces an unreachable server and a refused sheet as errors, not an empty inbox", async () => {
    window.__MUSE_BOOT__ = boot();
    installChannel((command) =>
      command === "mail.connect"
        ? {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              inbox: "INBOX",
              error: "Mail connection timed out; nothing was sent or changed.",
              sentence:
                "The mail read did not finish: Mail connection timed out; nothing was sent or changed.",
            }),
          }
        : { ok: true, ...boot() },
    );

    render(<Mail />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() => expect(screen.getAllByText(/timed out/).length).toBeGreaterThan(0));
    expect(screen.queryByText("The inbox is empty.")).toBeNull();

    // A sheet the app itself refuses answers before any socket opens, and that
    // is a different surface: the command line refused, not the mailbox read.
    installChannel((command) =>
      command === "mail.connect"
        ? { ok: false, error: "The port must be a number between 1 and 65535." }
        : { ok: true, ...boot() },
    );
    fireEvent.change(screen.getByLabelText("Port"), { target: { value: "imap" } });
    // The first link emptied the password box, so it is typed again here.
    type("Password", "s3cret-pass");
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(
        screen.getByText("Command failed: The port must be a number between 1 and 65535."),
      ).toBeInTheDocument(),
    );
    expect(document.querySelectorAll(".mail-row")).toHaveLength(0);
  });

  it("refuses a sheet with nothing typed before anything goes on the wire", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands = installChannel(() => ({ ok: true, ...boot() }));

    render(<Mail />);
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect(screen.getByText("Type the mail server's host first.")).toBeInTheDocument();
    expect(commands.filter((command) => command === "mail.connect")).toHaveLength(0);
  });

  it("shows a wrong password or an unreachable server as an error, not an empty inbox", async () => {
    window.__MUSE_BOOT__ = boot();
    installChannel((command) =>
      command === "mail.connect"
        ? {
            ok: true,
            ...boot({
              host: "imap.example.test",
              username: "reader",
              linked: true,
              loaded: true,
              error: "IMAP/SMTP authentication failed; check host, port and username.",
              sentence:
                "The mail read did not finish: IMAP/SMTP authentication failed; check host, port and username.",
            }),
          }
        : { ok: true, ...boot() },
    );

    render(<Mail />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    // The app's held state says it failed; the page prints that sentence.
    await waitFor(() =>
      expect(
        screen.getByText(/The mail read did not finish: IMAP\/SMTP authentication failed/),
      ).toBeInTheDocument(),
    );
    expect(document.querySelectorAll(".mail-row")).toHaveLength(0);
    expect(screen.queryByText("The inbox is empty.")).toBeNull();
  });

  it("opens a message and paints the body the crate fetched", async () => {
    const header = {
      from: "ada@example.test",
      subject: "Weekly report",
      date: "Mon, 01 Dec 2026",
      uid: 41,
    };
    window.__MUSE_BOOT__ = boot({
      host: "imap.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      inbox: "INBOX",
      rows: [header],
      sentence: "1 message(s) in INBOX.",
    });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "mail.read"
          ? {
              ok: true,
              ...boot({
                linked: true,
                loaded: true,
                inbox: "INBOX",
                rows: [header],
                body: {
                  uid: 41,
                  from: "ada@example.test",
                  subject: "Weekly report",
                  text: "The numbers are in.\nAll good.",
                  bytes: 29,
                  truncated: false,
                },
                bodySentence: "Message 41 — Weekly report — 29 bytes of plain text.",
                sentence: "1 message(s) in INBOX.",
              }),
            }
          : { ok: true, ...boot({ linked: true, loaded: true, inbox: "INBOX", rows: [header] }) },
      (request) => requests.push(request),
    );

    render(<Mail />);
    fireEvent.click(screen.getByRole("button", { name: "Open Weekly report" }));

    // The body is the crate's text, and the read asked for that message's id.
    await waitFor(() => expect(screen.getByText(/The numbers are in\./)).toBeInTheDocument());
    expect(requests.find((request) => request.cmd === "mail.read")).toMatchObject({ uid: 41 });
    expect(screen.getByText("Message 41 — Weekly report — 29 bytes of plain text.")).toBeInTheDocument();
    // A fetched body is not the inbox's empty state.
    expect(screen.queryByText("The inbox is empty.")).toBeNull();
  });

  it("shows a body that could not be read as its own failure, not an empty inbox", async () => {
    const header = {
      from: "ada@example.test",
      subject: "Weekly report",
      date: "Mon, 01 Dec 2026",
      uid: 41,
    };
    window.__MUSE_BOOT__ = boot({
      host: "imap.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      inbox: "INBOX",
      rows: [header],
      sentence: "1 message(s) in INBOX.",
    });
    installChannel((command) =>
      command === "mail.read"
        ? {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              inbox: "INBOX",
              rows: [header],
              body: null,
              openError: "Mail connection timed out; nothing was sent or changed.",
              bodySentence:
                "The message could not be read: Mail connection timed out; nothing was sent or changed.",
              sentence: "1 message(s) in INBOX.",
            }),
          }
        : { ok: true, ...boot({ linked: true, loaded: true, inbox: "INBOX", rows: [header] }) },
    );

    render(<Mail />);
    fireEvent.click(screen.getByRole("button", { name: "Open Weekly report" }));

    await waitFor(() =>
      expect(screen.getByText(/Message not opened: Mail connection timed out/)).toBeInTheDocument(),
    );
    // The inbox is still listed: the body failed, the listing did not.
    expect(document.querySelectorAll(".mail-row")).toHaveLength(1);
    expect(screen.queryByText("The inbox is empty.")).toBeNull();
    expect(screen.queryByLabelText("Message body")?.querySelector("pre")).toBeNull();
  });

  it("stages a message and sends it only on the approving press", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "imap.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      inbox: "INBOX",
      sentence: "No messages in INBOX.",
    });
    const commands = installChannel((command) => {
      if (command === "mail.stage") {
        return {
          ok: true,
          ...boot({
            linked: true,
            loaded: true,
            inbox: "INBOX",
            staged: {
              to: "ada@example.test",
              subject: "Hello",
              body: "Body",
              bytes: 32,
            },
            sentence:
              "No messages in INBOX. Staged a 32 byte message to ada@example.test with the subject “Hello”. Nothing has been sent yet: press Send message to approve it.",
          }),
        };
      }
      if (command === "mail.send") {
        return {
          ok: true,
          ...boot({
            linked: true,
            loaded: true,
            inbox: "INBOX",
            sent: "250 2.0.0 Ok: queued as 4XYZ",
            sentence: "No messages in INBOX. The server accepted the message: 250 2.0.0 Ok: queued as 4XYZ.",
          }),
        };
      }
      return { ok: true, ...boot({ linked: true, loaded: true, inbox: "INBOX" }) };
    });

    render(<Mail />);
    type("To", "ada@example.test");
    type("Subject", "Hello");
    type("Message", "Body");
    fireEvent.click(screen.getByRole("button", { name: "Stage message" }));

    await waitFor(() => expect(screen.getByText(/^Staged \(/)).toBeInTheDocument());
    expect(commands).not.toContain("mail.send");

    fireEvent.click(screen.getByRole("button", { name: "Send message" }));
    await waitFor(() => expect(commands.filter((command) => command === "mail.send")).toHaveLength(1));
    await waitFor(() => expect(screen.getByText(/The server accepted the message/)).toBeInTheDocument());
  });

  it("refuses a draft with no recipient before it is staged", async () => {
    window.__MUSE_BOOT__ = boot({ linked: true, loaded: true, inbox: "INBOX" });
    const commands = installChannel(() => ({
      ok: true,
      ...boot({ linked: true, loaded: true, inbox: "INBOX" }),
    }));

    render(<Mail />);
    fireEvent.click(screen.getByRole("button", { name: "Stage message" }));

    expect(screen.getByText("Type the recipient's address first.")).toBeInTheDocument();
    expect(commands).not.toContain("mail.stage");
  });
});

// The press's own failure: a refused send is the message's sentence, not a
// failed read.
describe("the Mail page's press failures", () => {
  it("paints a refused send as the message's own failure, never a failed read", async () => {
    window.__MUSE_BOOT__ = boot({
      linked: true,
      loaded: true,
      inbox: "INBOX",
      rows: [message],
      sendError: "authentication failed",
      sentence: "The message could not be sent: authentication failed",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Mail />);

    await waitFor(() =>
      expect(screen.getAllByText(/The message could not be sent/).length).toBeGreaterThan(0),
    );
    expect(screen.queryByText(/read did not finish/)).toBeNull();
    expect(screen.queryByText(/The last read failed/)).toBeNull();
  });
});
