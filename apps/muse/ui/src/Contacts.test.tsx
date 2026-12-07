// The Contacts page's gate: real rows from the snapshot, an opened card's own
// fields, and the failure/empty states -- against the same channel the app
// speaks, no window, no server.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Contacts } from "./Contacts";
import { installChannel } from "./testChannel";
import type { ContactsSnapshot } from "./types";

const boot = (
  overrides: Partial<ContactsSnapshot> = {},
): ContactsSnapshot & { page: "contacts" } => ({
  page: "contacts",
  host: "",
  port: 443,
  username: "",
  path: "/",
  linked: false,
  books: [],
  rows: [],
  unread: 0,
  loaded: false,
  busy: false,
  error: null,
  detail: null,
  opening: false,
  openError: null,
  sentence:
    "No address book linked yet. Enter the server, account and password -- this page keeps them in memory for this session only, and never writes them down.",
  detailSentence: "No contact is open.",
  ...overrides,
});

const colleagues = [{ name: "Colleagues", path: "/dav/addressbooks/user/colleagues/" }];

const rows = [
  {
    name: "Ada Lovelace",
    email: "ada@example.test",
    organization: "Analytical Engines",
    href: "/dav/addressbooks/user/colleagues/ada.vcf",
  },
  {
    name: "Grace Hopper",
    email: "grace@example.test",
    organization: "US Navy",
    href: "/dav/addressbooks/user/colleagues/grace.vcf",
  },
];

const ada = {
  href: "/dav/addressbooks/user/colleagues/ada.vcf",
  uid: "ada-uid",
  name: "Ada Lovelace",
  emails: ["ada@example.test", "ada@analytical.test"],
  phones: ["+44 20 7946 0000"],
  organization: "Analytical Engines",
  title: "Mathematician",
  note: "First programmer, arguably.",
};

describe("the Contacts web page", () => {
  it("renders the rows the service returned, in its own order", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      rows,
      sentence: "2 contact(s) across 1 address book(s).",
    });
    const commands = installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Contacts />);

    await waitFor(() => expect(screen.getByText("Ada Lovelace")).toBeInTheDocument());
    expect(screen.getByText("Grace Hopper")).toBeInTheDocument();
    expect(document.querySelectorAll(".contact-row")).toHaveLength(2);
    expect(screen.getByText("Analytical Engines · ada@example.test")).toBeInTheDocument();
    expect(commands).toContain("contacts.snapshot");
    // Nothing on this page is a fixture: the empty state is not shown.
    expect(screen.queryByText("No contacts in these address books.")).toBeNull();
  });

  it("opens the selected contact and paints the card's own fields", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      rows,
      sentence: "2 contact(s) across 1 address book(s).",
    });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "contacts.open"
          ? {
              ok: true,
              ...boot({
                linked: true,
                loaded: true,
                books: colleagues,
                rows,
                detail: ada,
                detailSentence: "Ada Lovelace — 2 email(s), 1 phone(s).",
                sentence: "2 contact(s) across 1 address book(s).",
              }),
            }
          : { ok: true, ...boot({ linked: true, loaded: true, books: colleagues, rows }) },
      (request) => requests.push(request),
    );

    render(<Contacts />);
    fireEvent.click(screen.getByRole("button", { name: "Open Ada Lovelace" }));

    await waitFor(() => expect(screen.getByText("email: ada@analytical.test")).toBeInTheDocument());
    // The read asked for that card's own href.
    expect(requests.find((request) => request.cmd === "contacts.open")).toMatchObject({
      href: "/dav/addressbooks/user/colleagues/ada.vcf",
    });
    expect(screen.getByText("Ada Lovelace — 2 email(s), 1 phone(s).")).toBeInTheDocument();
    expect(screen.getByText("email: ada@example.test")).toBeInTheDocument();
    expect(screen.getByText("phone: +44 20 7946 0000")).toBeInTheDocument();
    expect(screen.getByText("Analytical Engines")).toBeInTheDocument();
    expect(screen.getByText("Mathematician")).toBeInTheDocument();
    expect(screen.getByText("First programmer, arguably.")).toBeInTheDocument();
    // The listing itself did not become empty.
    expect(document.querySelectorAll(".contact-row")).toHaveLength(2);
  });

  it("says it is reading while the card is still on the wire", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      rows,
      sentence: "2 contact(s) across 1 address book(s).",
    });
    installChannel(
      (command) =>
        command === "contacts.open"
          ? {
              ok: true,
              ...boot({
                linked: true,
                loaded: true,
                books: colleagues,
                rows,
                detail: ada,
                detailSentence: "Ada Lovelace — 2 email(s), 1 phone(s).",
                sentence: "2 contact(s) across 1 address book(s).",
              }),
            }
          : { ok: true, ...boot({ linked: true, loaded: true, books: colleagues, rows }) },
      undefined,
      (command) => (command === "contacts.open" ? 120 : 0),
    );

    render(<Contacts />);
    fireEvent.click(screen.getByRole("button", { name: "Open Ada Lovelace" }));

    // Loading is its own sentence, not "no contact is open".
    await waitFor(() => expect(screen.getByText("Reading the contact…")).toBeInTheDocument());
    expect(screen.queryByText("No contact is open.")).toBeNull();
    await waitFor(() => expect(screen.getByText("email: ada@example.test")).toBeInTheDocument());
  });

  it("keeps a card that could not be read apart from the listing", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      rows,
      sentence: "2 contact(s) across 1 address book(s).",
    });
    installChannel((command) =>
      command === "contacts.open"
        ? {
            ok: true,
            ...boot({
              linked: true,
              loaded: true,
              books: colleagues,
              rows,
              detail: null,
              openError: "the server answered HTTP 500",
              detailSentence: "The contact could not be read: the server answered HTTP 500",
              sentence: "2 contact(s) across 1 address book(s).",
            }),
          }
        : { ok: true, ...boot({ linked: true, loaded: true, books: colleagues, rows }) },
    );

    render(<Contacts />);
    fireEvent.click(screen.getByRole("button", { name: "Open Ada Lovelace" }));

    await waitFor(() =>
      expect(screen.getByText("Contact not opened: the server answered HTTP 500")).toBeInTheDocument(),
    );
    // The list is still there, and no invented field is painted.
    expect(document.querySelectorAll(".contact-row")).toHaveLength(2);
    expect(screen.queryByText("email: ada@example.test")).toBeNull();
    expect(screen.queryByText("No contacts in these address books.")).toBeNull();
  });

  it("says it is unlinked instead of showing an empty address book", async () => {
    window.__MUSE_BOOT__ = boot();
    const commands = installChannel(() => ({ ok: true, ...boot() }));

    render(<Contacts />);

    await waitFor(() =>
      expect(screen.getAllByText(/No address book linked yet/).length).toBeGreaterThan(0),
    );
    expect(commands).toContain("contacts.snapshot");
    expect(document.querySelectorAll(".contact-row")).toHaveLength(0);
    expect(screen.queryByText("No contacts in these address books.")).toBeNull();
  });

  it("shows a failed read as an error, not as an empty address book", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      error: "address book discovery failed: the server answered HTTP 500",
      sentence:
        "The contacts read did not finish: address book discovery failed: the server answered HTTP 500",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Contacts />);

    await waitFor(() =>
      expect(
        screen.getAllByText(/The contacts read did not finish: address book discovery failed/)
          .length,
      ).toBeGreaterThan(0),
    );
    expect(screen.getByText("Nothing to show: the contacts read did not answer.")).toBeInTheDocument();
    expect(screen.queryByText("No contacts in these address books.")).toBeNull();
    expect(document.querySelectorAll(".contact-row")).toHaveLength(0);
  });

  it("separates an empty address book from a failure", async () => {
    window.__MUSE_BOOT__ = boot({
      host: "dav.example.test",
      username: "reader",
      linked: true,
      loaded: true,
      books: colleagues,
      rows: [],
      sentence: "No contacts in 1 address book(s).",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Contacts />);

    await waitFor(() =>
      expect(screen.getByText("No contacts in these address books.")).toBeInTheDocument(),
    );
    expect(screen.queryByText("Nothing to show: the contacts read did not answer.")).toBeNull();
    expect(screen.queryByText(/could not be read/)).toBeNull();
  });
});

// The add-contact write path: a card typed here is staged locally against the
// book the picker names, and only the approving press sends it. A refused press
// is the press's own sentence, never the books read's.
describe("the Contacts add-contact sheet", () => {
  const booked = {
    host: "dav.example.test",
    username: "reader",
    linked: true,
    loaded: true,
    books: colleagues,
    rows,
    selected: "/dav/addressbooks/user/colleagues/",
    sentence: "2 contact(s) across 1 address book(s).",
  };
  const stagedCard = {
    name: "Ada Lovelace",
    email: "ada@example.test",
    phone: "+44 20 7946 0000",
    book: "Colleagues",
    book_path: "/dav/addressbooks/user/colleagues/",
  };

  it("stages the typed card against the picked book, then approves it once", async () => {
    window.__MUSE_BOOT__ = boot(booked);
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) => {
        if (command === "contacts.stage") {
          return {
            ok: true,
            ...boot({
              ...booked,
              staged: stagedCard,
              sentence:
                "2 contact(s) across 1 address book(s). Staged “Ada Lovelace” in Colleagues (/dav/addressbooks/user/colleagues/). Nothing has been sent yet: press Add contact to approve it.",
            }),
          };
        }
        if (command === "contacts.add") {
          return {
            ok: true,
            ...boot({
              ...booked,
              added: "/dav/addressbooks/user/colleagues/muse-1.vcf",
              sentence:
                "2 contact(s) across 1 address book(s). The service accepted the card; the address books were read again to prove it is listed.",
            }),
          };
        }
        return { ok: true, ...boot(booked) };
      },
      (request) => requests.push(request),
    );

    render(<Contacts />);
    fireEvent.change(screen.getByLabelText("Given name"), { target: { value: "Ada" } });
    fireEvent.change(screen.getByLabelText("Family name"), { target: { value: "Lovelace" } });
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "ada@example.test" } });
    fireEvent.change(screen.getByLabelText("Phone"), { target: { value: "+44 20 7946 0000" } });
    fireEvent.click(screen.getByRole("button", { name: "Stage contact" }));

    await waitFor(() =>
      expect(screen.getByText(/Staged: Ada Lovelace in Colleagues/)).toBeInTheDocument(),
    );
    // The draft the app staged carries the typed fields and the picked book.
    expect(requests.find((request) => request.cmd === "contacts.stage")).toMatchObject({
      given: "Ada",
      family: "Lovelace",
      email: "ada@example.test",
      phone: "+44 20 7946 0000",
      book: "/dav/addressbooks/user/colleagues/",
    });

    // The approving press exists only after a card is staged, and asks for
    // nothing: the bytes are the app's own staged card.
    fireEvent.click(screen.getByRole("button", { name: "Add contact" }));
    await waitFor(() =>
      expect(requests.filter((request) => request.cmd === "contacts.add")).toHaveLength(1),
    );
    await waitFor(() =>
      expect(screen.getByText(/The service accepted the card/)).toBeInTheDocument(),
    );
  });

  it("refuses a nameless card before a command is sent", async () => {
    window.__MUSE_BOOT__ = boot(booked);
    const commands = installChannel(() => ({ ok: true, ...boot(booked) }));

    render(<Contacts />);
    fireEvent.click(screen.getByRole("button", { name: "Stage contact" }));

    await waitFor(() =>
      expect(screen.getByText("Type the contact's name first.")).toBeInTheDocument(),
    );
    expect(commands).not.toContain("contacts.stage");
  });

  it("paints a refused stage as the contact's own failure, never a failed read", async () => {
    window.__MUSE_BOOT__ = boot({
      ...booked,
      stageError: "Type the contact's name first.",
      sentence: "The contact could not be staged: Type the contact's name first.",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Contacts />);

    await waitFor(() =>
      expect(screen.getAllByText(/could not be staged/).length).toBeGreaterThan(0),
    );
    expect(screen.queryByText(/read did not finish/)).toBeNull();
    // The listing is untouched by a press failure.
    expect(document.querySelectorAll(".contact-row")).toHaveLength(2);
  });

  it("paints a refused add in the add's own words", async () => {
    window.__MUSE_BOOT__ = boot({
      ...booked,
      addError: "a card with that address already exists; not overwritten",
      sentence:
        "The contact could not be added: a card with that address already exists; not overwritten",
    });
    installChannel(() => ({ ok: true, ...window.__MUSE_BOOT__ }));

    render(<Contacts />);

    await waitFor(() =>
      expect(screen.getAllByText(/The contact could not be added/).length).toBeGreaterThan(0),
    );
    expect(screen.queryByText(/read did not finish/)).toBeNull();
  });
});

describe("editing an opened contact", () => {
  it("stages locally, then saves with one approving press", async () => {
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) => {
        const base = boot({ linked: true, books: colleagues, rows, loaded: true, detail: ada });
        if (command === "contacts.edit") {
          return {
            ...base,
            stagedEdit: {
              href: ada.href,
              name: "Ada King",
              organization: "Analytical Engines Ltd",
            },
            sentence: "Staged an edit. Nothing has been sent yet.",
          };
        }
        if (command === "contacts.edit_confirm") {
          return {
            ...base,
            edited: ada.href,
            sentence: "The service accepted the edit.",
          };
        }
        return base;
      },
      (request) => seen.push(request),
    );

    render(<Contacts />);
    await waitFor(() => expect(screen.getByLabelText("Open Ada Lovelace")).toBeTruthy());
    fireEvent.click(screen.getByLabelText("Open Ada Lovelace"));
    await waitFor(() => expect(screen.getByLabelText("Edit name")).toBeTruthy());

    fireEvent.change(screen.getByLabelText("Edit name"), { target: { value: "Ada King" } });
    fireEvent.change(screen.getByLabelText("Edit organization"), {
      target: { value: "Analytical Engines Ltd" },
    });
    fireEvent.click(screen.getByText("Stage edit"));

    await waitFor(() => expect(commands).toContain("contacts.edit"));
    const staged = seen.find((request) => request.cmd === "contacts.edit");
    expect(staged).toMatchObject({
      href: ada.href,
      name: "Ada King",
      organization: "Analytical Engines Ltd",
    });
    await waitFor(() => expect(screen.getByText(/Staged edit: Ada King/)).toBeTruthy());

    fireEvent.click(screen.getByText("Save edit"));
    await waitFor(() => expect(commands).toContain("contacts.edit_confirm"));
    await waitFor(() =>
      expect(screen.getByText(/read again to prove it is listed/)).toBeTruthy(),
    );
  });
});
