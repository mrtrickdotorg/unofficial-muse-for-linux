// The Calendar page's gate: the sheet, the agenda, the staged creation, and
// the refusals -- against the same channel the app speaks, no window, no server.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Calendar } from "./Calendar";
import { installChannel } from "./testChannel";
import type { CalendarSnapshot } from "./types";

const boot = (
  overrides: Partial<CalendarSnapshot> = {},
): CalendarSnapshot & { page: "calendar" } => ({
  page: "calendar",
  host: "",
  port: 443,
  username: "",
  path: "/",
  linked: false,
  rows: [],
  calendars: 0,
  unread: 0,
  loaded: false,
  busy: false,
  error: null,
  staged: null,
  added: null,
  sentence:
    "No calendar linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down.",
  ...overrides,
});

const event = {
  title: "Standup",
  when: "2026-12-01 09:00 UTC",
  calendar: "Work",
};

const type = (label: string, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } });

const sheet = () => {
  type("CalDAV server", "dav.example.test");
  type("User name", "reader");
  type("Password", "s3cret-pass");
};

describe("the Calendar web page", () => {
  it("re-reads the agenda from the session's own link, with no sheet", async () => {
    window.__MUSE_BOOT__ = boot({ linked: true, loaded: true, calendars: 1 });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "calendar.read"
          ? {
              ok: true,
              ...boot({
                linked: true,
                loaded: true,
                calendars: 1,
                rows: [event],
                sentence: "1 event(s) in the next 7 days across 1 calendar(s).",
              }),
            }
          : { ok: true, ...boot({ linked: true, loaded: true, calendars: 1 }) },
      (request) => requests.push(request),
    );

    render(<Calendar />);
    fireEvent.click(screen.getByRole("button", { name: "Read again" }));

    await waitFor(() => expect(screen.getByText("Standup")).toBeInTheDocument());
    // The press is the read op itself, never a second Connect: the sheet's
    // password box is empty by the time a page is linked.
    expect(requests[requests.length - 1]?.cmd).toBe("calendar.read");
  });

  it("connects with the typed sheet and paints the agenda it read", async () => {
    window.__MUSE_BOOT__ = boot();
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "calendar.connect"
          ? {
              ok: true,
              ...boot({
                host: "dav.example.test",
                username: "reader",
                linked: true,
                loaded: true,
                calendars: 1,
                rows: [event],
                sentence: "1 event(s) in the next 7 days across 1 calendar(s).",
              }),
            }
          : { ok: true, ...boot() },
      (request) => requests.push(request),
    );

    render(<Calendar />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() => expect(screen.getByText("Standup")).toBeInTheDocument());
    expect(document.querySelectorAll(".calendar-row")).toHaveLength(1);
    expect(
      screen.getByText("1 event(s) in the next 7 days across 1 calendar(s)."),
    ).toBeInTheDocument();
    // The password travels to the app once, in the connect request...
    expect(requests.find((request) => request.cmd === "calendar.connect")).toMatchObject({
      host: "dav.example.test",
      port: "443",
      username: "reader",
      password: "s3cret-pass",
    });
    // ...and the page does not keep it afterwards.
    expect((screen.getByLabelText("Password") as HTMLInputElement).value).toBe("");
  });

  it("says the calendar is unlinked instead of showing an empty agenda", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands = installChannel(() => ({ ok: true, ...boot() }));

    render(<Calendar />);

    await waitFor(() =>
      expect(screen.getAllByText(/No calendar linked yet/).length).toBeGreaterThan(0),
    );
    expect(commands).toContain("calendar.snapshot");
    expect(document.querySelectorAll(".calendar-row")).toHaveLength(0);
    // Unlinked is not the same sentence as a linked account with nothing on it.
    expect(screen.queryByText("No events in the next seven days.")).toBeNull();
  });

  it("surfaces a wrong password and an unreachable server as errors, not an empty agenda", async () => {
    window.__MUSE_BOOT__ = boot();
    installChannel((command) =>
      command === "calendar.connect"
        ? {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              error: "authentication failed",
              sentence: "The calendar read did not finish: authentication failed",
            }),
          }
        : { ok: true, ...boot() },
    );

    render(<Calendar />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(
        screen.getByText("The calendar read did not finish: authentication failed"),
      ).toBeInTheDocument(),
    );
    expect(screen.queryByText("No events in the next seven days.")).toBeNull();

    // An unreachable server arrives the same way: the crate's own text.
    installChannel((command) =>
      command === "calendar.connect"
        ? {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              error: "error sending request for url (https://dav.example.test/): connection refused",
              sentence:
                "The calendar read did not finish: error sending request for url (https://dav.example.test/): connection refused",
            }),
          }
        : { ok: true, ...boot() },
    );
    // The page emptied its password box after the first link, on purpose, so
    // the second press needs it typed again.
    type("Password", "s3cret-pass");
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    // The status line and the failure banner both carry it; that is the point.
    await waitFor(() =>
      expect(screen.getAllByText(/connection refused/).length).toBeGreaterThan(0),
    );
    expect(document.querySelectorAll(".calendar-row")).toHaveLength(0);
  });

  it("refuses a sheet with nothing typed before anything goes on the wire", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands = installChannel(() => ({ ok: true, ...boot() }));

    render(<Calendar />);
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect(screen.getByText("Type the calendar server's host first.")).toBeInTheDocument();
    expect(commands.filter((command) => command === "calendar.connect")).toHaveLength(0);
  });

  it("shows the server's refusal as an error, never as an empty agenda", async () => {
    window.__MUSE_BOOT__ = boot();
    installChannel((command) =>
      command === "calendar.connect"
        ? { ok: false, error: "authentication failed" }
        : { ok: true, ...boot() },
    );

    render(<Calendar />);
    sheet();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(screen.getByText("Command failed: authentication failed")).toBeInTheDocument(),
    );
    expect(document.querySelectorAll(".calendar-row")).toHaveLength(0);
    // The empty state does not claim the account has no events.
    expect(screen.queryByText("No events in the next seven days.")).toBeNull();
  });

  it("stages an event and sends it only on the approving press", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      calendars: 1,
      sentence: "No events in the next 7 days across 1 calendar(s).",
    });
    const commands = installChannel((command) => {
      if (command === "calendar.stage") {
        return {
          ok: true,
          ...boot({
            linked: true,
            loaded: true,
            calendars: 1,
            staged: {
              title: "Standup",
              when: "2026-12-01 09:00 UTC → 2026-12-01 09:30 UTC",
              calendar: "Work",
              calendar_path: "/dav/calendars/reader/work/",
            },
            sentence:
              "No events in the next 7 days across 1 calendar(s). Staged “Standup” on Work (2026-12-01 09:00 UTC → 2026-12-01 09:30 UTC). Nothing has been sent yet: press Add to calendar to approve it.",
          }),
        };
      }
      if (command === "calendar.add") {
        return {
          ok: true,
          ...boot({
            linked: true,
            loaded: true,
            calendars: 1,
            rows: [event],
            added: "/work/standup.ics",
            sentence:
              "1 event(s) in the next 7 days across 1 calendar(s). The service accepted the event; the agenda was read again to prove it is listed.",
          }),
        };
      }
      return { ok: true, ...boot({ linked: true, loaded: true, calendars: 1 }) };
    });

    render(<Calendar />);
    type("Event title", "Standup");
    type("Starts (UTC)", "2026-12-01T09:00");
    type("Ends (UTC)", "2026-12-01T09:30");
    fireEvent.click(screen.getByRole("button", { name: "Stage event" }));

    await waitFor(() => expect(screen.getByText(/^Staged: /)).toBeInTheDocument());
    // Staging is local: nothing has been approved yet.
    expect(commands).not.toContain("calendar.add");

    fireEvent.click(screen.getByRole("button", { name: "Add to calendar" }));
    await waitFor(() =>
      expect(commands.filter((command) => command === "calendar.add")).toHaveLength(1),
    );
    await waitFor(() => expect(screen.getByText("Standup")).toBeInTheDocument());
  });

  it("stages into the calendar the picker holds, not the first one read", async () => {
    const work = "/dav/calendars/reader/work/";
    const home = "/dav/calendars/reader/home/";
    const choices = [
      { name: "Work", path: work },
      { name: "Home", path: home },
    ];
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      calendars: 2,
      choices,
      selected: work,
      sentence: "No events in the next 7 days across 2 calendar(s).",
    });
    const requests: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) => {
        if (command === "calendar.stage") {
          return {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              calendars: 2,
              choices,
              selected: home,
              staged: {
                title: "Planning",
                when: "2026-12-01 09:00 UTC → 2026-12-01 09:30 UTC",
                calendar: "Home",
                calendar_path: home,
              },
              sentence:
                "No events in the next 7 days across 2 calendar(s). Staged “Planning” on Home.",
            }),
          };
        }
        return {
          ok: true,
          ...boot({ linked: true, loaded: true, calendars: 2, choices, selected: home }),
        };
      },
      (request) => requests.push(request),
    );

    render(<Calendar />);
    // The picker offers what the read named, and moves when the reader picks.
    const picker = screen.getByLabelText("Calendar") as HTMLSelectElement;
    await waitFor(() => expect(picker.options).toHaveLength(2));
    fireEvent.change(picker, { target: { value: home } });
    type("Event title", "Planning");
    type("Starts (UTC)", "2026-12-01T09:00");
    type("Ends (UTC)", "2026-12-01T09:30");
    fireEvent.click(screen.getByRole("button", { name: "Stage event" }));

    await waitFor(() => expect(screen.getByText(/^Staged: /)).toBeInTheDocument());
    // The picked path is what the draft carries, so the PUT cannot land in Work.
    expect(requests.find((request) => request.cmd === "calendar.stage")).toMatchObject({
      calendar: home,
      title: "Planning",
    });
    // The preview names the destination, and approval is still one press away.
    expect(screen.getByText(/Staged: Planning on Home/)).toBeInTheDocument();
    expect(commands).not.toContain("calendar.add");
    fireEvent.click(screen.getByRole("button", { name: "Add to calendar" }));
    await waitFor(() =>
      expect(commands.filter((command) => command === "calendar.add")).toHaveLength(1),
    );
  });

  it("forgets the session and takes the password out of the page", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      calendars: 1,
      rows: [event],
      sentence: "1 event(s) in the next 7 days across 1 calendar(s).",
    });
    const commands = installChannel((command) =>
      command === "calendar.forget" ? { ok: true, ...boot() } : { ok: true, ...boot() },
    );

    render(<Calendar />);
    fireEvent.click(screen.getByRole("button", { name: "Forget" }));

    await waitFor(() =>
      expect(document.querySelector(".connector-status")?.textContent ?? "").toContain(
        "No calendar linked yet",
      ),
    );
    expect(commands).toContain("calendar.forget");
    expect(document.querySelectorAll(".calendar-row")).toHaveLength(0);
  });
});

// The press's own failure: the page paints the event's refusal, not a read's.
describe("the Calendar page's press failures", () => {
  it("paints a refused stage as the event's own failure, never a failed read", async () => {
    window.__MUSE_BOOT__ = boot({
      linked: true,
      loaded: true,
      calendars: 1,
      rows: [event],
      stageError: "Type the event's title first.",
      sentence: "The event could not be staged: Type the event's title first.",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Calendar />);

    await waitFor(() =>
      expect(screen.getAllByText(/The event could not be staged/).length).toBeGreaterThan(0),
    );
    expect(screen.queryByText(/read did not finish/)).toBeNull();
    expect(screen.queryByText(/The last read failed/)).toBeNull();
  });
});
