// The Memory page's gate: search, open one passage, and the honest empty and
// refusal cases, against the same channel the app speaks -- no window, no
// service.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Memory } from "./Memory";
import { installChannel } from "./testChannel";
import type { MemorySnapshot } from "./types";

const bootPayload = (
  overrides: Partial<MemorySnapshot> = {},
): MemorySnapshot & { page: "memory" } => ({
  page: "memory",
  query: "",
  rows: [],
  recognized: 0,
  skipped: 0,
  loaded: false,
  searching: false,
  error: null,
  entry: null,
  sentence:
    "No memory search yet. Type words and press Search memory -- reading memory writes nothing.",
  ...overrides,
});

const hit = (uri: string, text: string, source: string) => ({
  memory_uri: uri,
  text,
  source,
});

const type = (words: string) =>
  fireEvent.change(screen.getByLabelText("Search memory"), {
    target: { value: words },
  });

describe("the Memory web page", () => {
  it("searches memory and paints the hits the app read", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel(
      (command) => {
        if (command === "memory.search") {
          return {
            ok: true,
            ...bootPayload({
              query: "parking",
              rows: [
                hit(
                  "memory://notes/parking",
                  "Parking is behind the gate.",
                  "/notes/car.md:4-6 · note",
                ),
              ],
              recognized: 1,
              loaded: true,
              sentence: "1 hit(s) for “parking”.",
            }),
          };
        }
        return { ok: true, ...bootPayload() };
      },
      undefined,
    );

    render(<Memory />);

    type("parking");
    fireEvent.click(screen.getByRole("button", { name: "Search memory" }));

    await waitFor(() =>
      expect(screen.getByText("Parking is behind the gate.")).toBeInTheDocument(),
    );
    expect(screen.getByText("/notes/car.md:4-6 · note")).toBeInTheDocument();
    // The sentence is the native page's own, not a second wording.
    expect(screen.getByText("1 hit(s) for “parking”.")).toBeInTheDocument();
    expect(commands.filter((command) => command === "memory.search")).toHaveLength(1);
  });

  it("opens one hit and paints the passage the app read", async () => {
    const rows = [
      hit(
        "memory://notes/parking",
        "Parking is behind the gate.",
        "/notes/car.md:4-6 · note",
      ),
    ];
    window.__MUSE_BOOT__ = bootPayload({
      query: "parking",
      rows,
      recognized: 1,
      loaded: true,
      sentence: "1 hit(s) for “parking”.",
    });
    const commands = installChannel(
      (command) => {
        if (command === "memory.open") {
          return {
            ok: true,
            ...bootPayload({
              query: "parking",
              rows,
              recognized: 1,
              loaded: true,
              sentence: "1 hit(s) for “parking”.",
              entry: {
                memory_uri: "memory://notes/parking",
                found: true,
                text: "Parking is behind the gate.\nGate code 4411.",
                source: "/notes/car.md:4-6",
                reason: null,
              },
            }),
          };
        }
        return {
          ok: true,
          ...bootPayload({
            query: "parking",
            rows,
            recognized: 1,
            loaded: true,
            sentence: "1 hit(s) for “parking”.",
          }),
        };
      },
      undefined,
    );

    render(<Memory />);

    fireEvent.click(
      await screen.findByRole("button", { name: /Parking is behind the gate/ }),
    );

    await waitFor(() =>
      expect(screen.getByText(/Gate code 4411/)).toBeInTheDocument(),
    );
    expect(commands.filter((command) => command === "memory.open")).toHaveLength(1);
  });

  it("says nothing matched when the search comes back empty", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    installChannel(
      (command) =>
        command === "memory.search"
          ? {
              ok: true,
              ...bootPayload({
                query: "zebra",
                loaded: true,
                sentence: "No memories matched “zebra”.",
              }),
            }
          : { ok: true, ...bootPayload() },
      undefined,
    );

    render(<Memory />);

    type("zebra");
    fireEvent.click(screen.getByRole("button", { name: "Search memory" }));

    await waitFor(() =>
      expect(screen.getByText("No memories matched “zebra”.")).toBeInTheDocument(),
    );
    expect(screen.getByText("No memories matched.")).toBeInTheDocument();
    // Nothing was opened, and the page does not pretend a passage is there.
    expect(document.querySelector(".memory-entry-text")).toBeNull();
  });

  it("refuses words with no content before anything goes on the wire", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel(() => ({ ok: true, ...bootPayload() }), undefined);

    render(<Memory />);

    type("   ");
    fireEvent.click(screen.getByRole("button", { name: "Search memory" }));

    expect(screen.getByText("Type words to search for first.")).toBeInTheDocument();
    expect(commands.filter((command) => command === "memory.search")).toHaveLength(0);
  });
});
