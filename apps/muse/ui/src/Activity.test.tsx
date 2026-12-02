// The Activity page's gate: the log the app holds, its honest unread state, the
// Refresh read and a refusal that keeps the rows already painted -- against the
// same channel the app speaks, with no window and no service.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Activity } from "./Activity";
import { installChannel } from "./testChannel";
import type { ActivitySnapshot } from "./types";

const bootPayload = (overrides: Partial<ActivitySnapshot> = {}): ActivitySnapshot => ({
  loaded: true,
  days: [],
  note: null,
  ...overrides,
});

const day = (date: string, count: number, entries: ActivitySnapshot["days"][number]["activities"]) => ({
  date,
  count,
  activities: entries,
});

const entry = (overrides: Partial<ActivitySnapshot["days"][number]["activities"][number]> = {}) => ({
  timestamp: "2026-12-01T23:58:27Z",
  type: "web_search",
  title: "Searched: the web",
  status_title: "Searched the web",
  subtitle: "",
  status: "success",
  task_label: "Web search",
  ...overrides,
});

describe("the Activity web page", () => {
  it("paints the days and rows the app read, and names what it holds", async () => {
    window.__MUSE_BOOT__ = { ...bootPayload(), page: "activity" };
    installChannel(() => ({
      ok: true,
      ...bootPayload({
        days: [
          day("2026-12-01", 2, [
            entry(),
            entry({
              timestamp: "2026-12-01T22:00:00Z",
              status_title: "Ran a command",
              status: "failure",
              task_label: "Shell",
              subtitle: "exit 1",
            }),
          ]),
          day("2026-11-30", 1, [
            entry({ timestamp: "2026-11-30T09:00:00Z", status_title: "Wrote a note", task_label: "" }),
          ]),
        ],
      }),
    }));

    render(<Activity />);

    await waitFor(() => expect(screen.getByText("2 day(s) and 3 entries read.")).toBeInTheDocument());
    expect(screen.getByText("2026-12-01 · 2 event(s)")).toBeInTheDocument();
    expect(screen.getByText("2026-11-30 · 1 event(s)")).toBeInTheDocument();
    expect(screen.getByText("Searched the web")).toBeInTheDocument();
    expect(screen.getByText("Ran a command")).toBeInTheDocument();
    expect(screen.getByText("failure · Shell")).toBeInTheDocument();
    expect(screen.getByText("exit 1")).toBeInTheDocument();
    // A row with no task label prints none: the separator is not left behind.
    expect(screen.getByText("Wrote a note")).toBeInTheDocument();
  });

  it("says the log has not been read rather than that it is empty", async () => {
    window.__MUSE_BOOT__ = { ...bootPayload({ loaded: false }), page: "activity" };
    installChannel(() => ({ ok: true, ...bootPayload({ loaded: false }) }));

    render(<Activity />);

    await waitFor(() =>
      expect(screen.getByText("The app has not read the activity log yet.")).toBeInTheDocument(),
    );
    expect(screen.queryByText(/event\(s\)/)).toBeNull();
  });

  it("reads once more when Refresh is pressed and paints that answer", async () => {
    window.__MUSE_BOOT__ = { ...bootPayload(), page: "activity" };
    let reads = 0;
    const commands = installChannel(() => {
      reads += 1;
      return {
        ok: true,
        ...bootPayload({
          days: reads === 1 ? [] : [day("2026-12-02", 1, [entry({ status_title: "Typed a line" })])],
        }),
      };
    });

    render(<Activity />);
    await waitFor(() => expect(screen.getByText("Nothing has been logged yet.")).toBeInTheDocument());

    // The rows can paint a render before the button leaves "Reading…":
    // wait for the button itself to say "Refresh" before pressing it.

    fireEvent.click(await screen.findByRole("button", { name: "Refresh" }));

    await waitFor(() => expect(screen.getByText("Typed a line")).toBeInTheDocument());
    expect(commands.filter((command) => command === "activity.snapshot")).toHaveLength(2);
  });

  it("keeps the rows it has when a read is refused, and names the refusal", async () => {
    window.__MUSE_BOOT__ = { ...bootPayload(), page: "activity" };
    let reads = 0;
    installChannel(() => {
      reads += 1;
      if (reads === 1) {
        return {
          ok: true,
          ...bootPayload({ days: [day("2026-12-01", 1, [entry({ status_title: "Held row" })])] }),
        };
      }
      return { ok: false, error: "the service refused the activity read" };
    });

    render(<Activity />);
    await waitFor(() => expect(screen.getByText("Held row")).toBeInTheDocument());

    fireEvent.click(await screen.findByRole("button", { name: "Refresh" }));

    await waitFor(() =>
      expect(screen.getByText(/the service refused the activity read/)).toBeInTheDocument(),
    );
    // The last good rows stay: a failed read proves nothing about the log.
    expect(screen.getByText("Held row")).toBeInTheDocument();
  });
});
