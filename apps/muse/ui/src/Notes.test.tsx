// The Notes page's gate: rows from the returned snapshot, a selected note's
// own fields, the empty state and a failure -- all through the same channel
// the app speaks, with no fixtures.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Notes } from "./Notes";
import { installChannel } from "./testChannel";
import type { NotesSnapshot } from "./types";

const boot = (overrides: Partial<NotesSnapshot> = {}): NotesSnapshot & { page: "notes" } => ({
  page: "notes",
  rows: [],
  loaded: false,
  busy: false,
  error: null,
  selected: null,
  opening: false,
  openError: null,
  armedDelete: null,
  sentence: "No notes read yet.",
  detailSentence: "No note is open. Write one above, or choose a note from the list.",
  ...overrides,
});

const rows = [
  { id: 2, title: "Trip plan", preview: "Ferry at 09:00", updated: "2026-11-27 09:15 UTC", chars: 20 },
  { id: 1, title: "Groceries", preview: "Milk and eggs", updated: "2026-11-26 18:02 UTC", chars: 13 },
];

const trip = {
  id: 2,
  title: "Trip plan",
  body: "Ferry at 09:00, back Sunday.",
  updated: "2026-11-27 09:15 UTC",
};

describe("the Notes web page", () => {
  it("renders the rows the store returned, in its own order", async () => {
    window.__MUSE_BOOT__ = boot({ rows, loaded: true, sentence: "2 note(s)." });
    const commands = installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Notes />);

    await waitFor(() => expect(screen.getByText("Trip plan")).toBeInTheDocument());
    expect(screen.getByText("Groceries")).toBeInTheDocument();
    expect(document.querySelectorAll(".note-row")).toHaveLength(2);
    expect(screen.getByText("2026-11-27 09:15 UTC · Ferry at 09:00")).toBeInTheDocument();
    expect(commands).toContain("notes.snapshot");
    // Nothing here is a fixture: the empty state is not shown.
    expect(screen.queryByText("No notes yet. Write the first one above.")).toBeNull();
  });

  it("opens the selected note and paints the store's own fields", async () => {
    window.__MUSE_BOOT__ = boot({ rows, loaded: true, sentence: "2 note(s)." });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "notes.open"
          ? {
              ok: true,
              ...boot({
                rows,
                loaded: true,
                selected: trip,
                sentence: "2 note(s).",
                detailSentence: 'Editing “Trip plan” (note 2, updated 2026-11-27 09:15 UTC).',
              }),
            }
          : { ok: true, ...boot({ rows, loaded: true, sentence: "2 note(s)." }) },
      (request) => requests.push(request),
    );

    render(<Notes />);
    fireEvent.click(screen.getByRole("button", { name: "Open Trip plan" }));

    await waitFor(() =>
      expect(screen.getAllByText("Ferry at 09:00, back Sunday.").length).toBeGreaterThan(0),
    );
    // The open asked for that note's own id.
    expect(requests.find((request) => request.cmd === "notes.open")).toMatchObject({ note: 2 });
    expect(
      screen.getByText("Editing “Trip plan” (note 2, updated 2026-11-27 09:15 UTC)."),
    ).toBeInTheDocument();
    expect(screen.getByText("note 2 · updated 2026-11-27 09:15 UTC")).toBeInTheDocument();
    // The editor carries the selected note's text, ready to replace it.
    expect(screen.getByLabelText("Note title")).toHaveValue("Trip plan");
    expect(screen.getByLabelText("Note body")).toHaveValue("Ferry at 09:00, back Sunday.");
    // The listing itself did not become empty.
    expect(document.querySelectorAll(".note-row")).toHaveLength(2);
  });

  it("says it is reading while the note is still being read", async () => {
    window.__MUSE_BOOT__ = boot({ rows, loaded: true, sentence: "2 note(s)." });
    installChannel(
      (command) =>
        command === "notes.open"
          ? {
              ok: true,
              ...boot({
                rows,
                loaded: true,
                selected: trip,
                sentence: "2 note(s).",
                detailSentence: 'Editing “Trip plan” (note 2, updated 2026-11-27 09:15 UTC).',
              }),
            }
          : { ok: true, ...boot({ rows, loaded: true, sentence: "2 note(s)." }) },
      undefined,
      (command) => (command === "notes.open" ? 120 : 0),
    );

    render(<Notes />);
    fireEvent.click(screen.getByRole("button", { name: "Open Trip plan" }));

    await waitFor(() => expect(screen.getByText("Reading the note…")).toBeInTheDocument());
    expect(screen.queryByText(/No note is open/)).toBeNull();
    await waitFor(() =>
      expect(screen.getAllByText("Ferry at 09:00, back Sunday.").length).toBeGreaterThan(0),
    );
  });

  it("writes a new note through the bridge and paints the returned row", async () => {
    window.__MUSE_BOOT__ = boot({ loaded: true, sentence: "No notes yet." });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "notes.create"
          ? {
              ok: true,
              ...boot({
                rows: [
                  {
                    id: 7,
                    title: "Groceries",
                    preview: "Milk and eggs",
                    updated: "2026-11-27 10:00 UTC",
                    chars: 13,
                  },
                ],
                loaded: true,
                selected: {
                  id: 7,
                  title: "Groceries",
                  body: "Milk and eggs",
                  updated: "2026-11-27 10:00 UTC",
                },
                sentence: "1 note(s).",
                detailSentence: 'Editing “Groceries” (note 7, updated 2026-11-27 10:00 UTC).',
              }),
            }
          : { ok: true, ...boot({ loaded: true, sentence: "No notes yet." }) },
      (request) => requests.push(request),
    );

    render(<Notes />);
    fireEvent.change(screen.getByLabelText("Note title"), { target: { value: "Groceries" } });
    fireEvent.change(screen.getByLabelText("Note body"), {
      target: { value: "Milk and eggs" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    await waitFor(() => expect(screen.getAllByText("Groceries").length).toBeGreaterThan(0));
    expect(requests.find((request) => request.cmd === "notes.create")).toMatchObject({
      title: "Groceries",
      body: "Milk and eggs",
    });
    expect(document.querySelectorAll(".note-row")).toHaveLength(1);
    expect(screen.queryByText("No notes yet. Write the first one above.")).toBeNull();
  });

  it("refuses an empty title without asking the app", async () => {
    window.__MUSE_BOOT__ = boot({ loaded: true, sentence: "No notes yet." });
    const requests: Record<string, unknown>[] = [];
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }), (request) =>
      requests.push(request),
    );

    render(<Notes />);
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    await waitFor(() =>
      expect(screen.getByText("Type the note's title first.")).toBeInTheDocument(),
    );
    expect(requests.find((request) => request.cmd === "notes.create")).toBeUndefined();
  });

  it("separates an empty notebook from a failure", async () => {
    window.__MUSE_BOOT__ = boot({ loaded: true, rows: [], sentence: "No notes yet." });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Notes />);

    await waitFor(() =>
      expect(screen.getByText("No notes yet. Write the first one above.")).toBeInTheDocument(),
    );
    expect(screen.queryByText("Nothing to show: the notes read did not answer.")).toBeNull();
    expect(document.querySelectorAll(".note-row")).toHaveLength(0);
  });

  it("shows a store that could not be read as a failure, not an empty notebook", async () => {
    window.__MUSE_BOOT__ = boot({
      rows: [],
      loaded: true,
      error: "the notes store is corrupt: store is not valid JSON",
      sentence:
        "The notes page could not read your notes: the notes store is corrupt: store is not valid JSON",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Notes />);

    await waitFor(() =>
      expect(
        screen.getAllByText(/The notes page could not read your notes/).length,
      ).toBeGreaterThan(0),
    );
    expect(
      screen.getByText("Nothing to show: the notes read did not answer."),
    ).toBeInTheDocument();
    expect(screen.queryByText("No notes yet. Write the first one above.")).toBeNull();
    expect(document.querySelectorAll(".note-row")).toHaveLength(0);
  });

  it("starts the store read itself when the process has read nothing yet", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands: string[] = [];
    installChannel(
      (command) =>
        command === "notes.read"
          ? { ok: true, ...boot({ rows, loaded: true, sentence: "2 note(s)." }) }
          : { ok: true, ...boot() },
      (request) => commands.push(String(request.cmd)),
    );

    render(<Notes />);

    // The page does not wait for a press: the worker read it starts fills the
    // rows, so an unread process shows the notebook rather than an empty page.
    await waitFor(() => expect(screen.getByText("Trip plan")).toBeInTheDocument());
    expect(commands).toContain("notes.snapshot");
    expect(commands).toContain("notes.read");
    expect(document.querySelectorAll(".note-row")).toHaveLength(2);
  });

  it("starts a new note through the bridge instead of replacing the selected one", async () => {
    window.__MUSE_BOOT__ = boot({
      rows,
      loaded: true,
      selected: trip,
      sentence: "2 note(s).",
      detailSentence: 'Editing “Trip plan” (note 2, updated 2026-11-27 09:15 UTC).',
    });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) => {
        if (command === "notes.new") {
          return {
            ok: true,
            ...boot({ rows, loaded: true, sentence: "2 note(s)." }),
          };
        }
        if (command === "notes.create") {
          return {
            ok: true,
            ...boot({
              rows: [
                {
                  id: 9,
                  title: "Fresh",
                  preview: "",
                  updated: "2026-11-27 11:00 UTC",
                  chars: 0,
                },
                ...rows,
              ],
              loaded: true,
              selected: {
                id: 9,
                title: "Fresh",
                body: "",
                updated: "2026-11-27 11:00 UTC",
              },
              sentence: "3 note(s).",
              detailSentence: 'Editing “Fresh” (note 9, updated 2026-11-27 11:00 UTC).',
            }),
          };
        }
        return {
          ok: true,
          ...boot({ rows, loaded: true, selected: trip, sentence: "2 note(s)." }),
        };
      },
      (request) => requests.push(request),
    );

    render(<Notes />);
    fireEvent.click(screen.getByRole("button", { name: "New note" }));

    // The app drops its selection, and the form empties with it.
    await waitFor(() => expect(requests.some((request) => request.cmd === "notes.new")).toBe(true));
    await waitFor(() => expect(screen.getByLabelText("Note title")).toHaveValue(""));

    fireEvent.change(screen.getByLabelText("Note title"), { target: { value: "Fresh" } });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    await waitFor(() =>
      expect(requests.some((request) => request.cmd === "notes.create")).toBe(true),
    );
    // Nothing replaced the note that was selected before the press.
    expect(requests.some((request) => request.cmd === "notes.edit")).toBe(false);
  });
});
