// The Connectors page's gate: the account's connector inventory, its unread
// state, the one detail read and a refusal that keeps both -- against the same
// channel the app speaks, with no window and no service.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Connectors } from "./Connectors";
import { installChannel } from "./testChannel";
import type { ConnectorDetail, ConnectorRow, ConnectorsSnapshot } from "./types";

const row = (overrides: Partial<ConnectorRow> = {}): ConnectorRow => ({
  id: "agentman_skills",
  name: "Agentman Skills",
  description: "Find, run and manage your team's reusable skills library",
  management_kind: "auth",
  state: "disconnected",
  needs_reauth: false,
  is_custom: false,
  supports_multiple_accounts: false,
  ...overrides,
});

const snapshot = (overrides: Partial<ConnectorsSnapshot> = {}): ConnectorsSnapshot => ({
  loaded: true,
  connectors: [],
  custom: [],
  note: null,
  ...overrides,
});

const detail = (overrides: Partial<ConnectorDetail> = {}): ConnectorDetail => ({
  connector: row(),
  action: { type: "oauth", url: "https://auth.example.test/authorize" },
  sections: [
    {
      label: "",
      groups: [
        {
          label: "Read permissions",
          methods: [
            { key: "read_one", label: "Read one", mode: "ask", mode_options: ["allow", "ask", "deny"] },
            { key: "read_two", label: "Read two", mode: "allow", mode_options: ["allow", "ask", "deny"] },
          ],
        },
      ],
    },
  ],
  ...overrides,
});

describe("the Connectors web page", () => {
  it("paints the rows the app holds and names what it read", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    installChannel(() => ({
      ok: true,
      ...snapshot({
        connectors: [
          row(),
          row({ id: "browser", name: "Browser", state: "connected", management_kind: "policy_only" }),
          row({ id: "acme", name: "Acme", is_custom: true, needs_reauth: true }),
        ],
        custom: [
          { name: "custom.cloudflare", hosts: ["api.cloudflare.com"], schema: "api_key", mode: "api_key", connected: true, disabled: false },
        ],
      }),
    }));

    render(<Connectors />);

    await waitFor(() =>
      expect(screen.getByText("3 connector(s) read, 1 connected, 1 custom.")).toBeInTheDocument(),
    );
    expect(screen.getByText("Agentman Skills")).toBeInTheDocument();
    expect(screen.getByText("Browser")).toBeInTheDocument();
    expect(screen.getByText("disconnected · auth")).toBeInTheDocument();
    expect(screen.getByText("agentman_skills")).toBeInTheDocument();
    // The service's re-auth warning rides the state, never invented.
    expect(screen.getByText("disconnected · needs reauth · auth · custom")).toBeInTheDocument();
    expect(screen.getByText("Custom connectors")).toBeInTheDocument();
    expect(screen.getByText(/api\.cloudflare\.com/)).toBeInTheDocument();
  });

  it("says the connectors have not been read rather than that none exist", async () => {
    window.__MUSE_BOOT__ = { ...snapshot({ loaded: false }), page: "connectors" };
    installChannel(() => ({ ok: true, ...snapshot({ loaded: false }) }));

    render(<Connectors />);

    await waitFor(() =>
      expect(screen.getByText("The app has not read the connectors yet.")).toBeInTheDocument(),
    );
    expect(screen.queryByText("The account names no connectors.")).toBeNull();
  });

  it("sends exactly one refresh when Refresh is pressed", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    let reads = 0;
    const commands = installChannel(() => {
      reads += 1;
      return {
        ok: true,
        ...snapshot({
          connectors: reads === 1 ? [] : [row({ name: "After refresh" })],
        }),
      };
    });

    render(<Connectors />);
    await waitFor(() => expect(screen.getByText("The account names no connectors.")).toBeInTheDocument());

    // The button is labelled "Reading…" and disabled while a read is in flight,
    // and the boot payload can paint the empty state before the page's first
    // snapshot has landed, so finding it by name straight after that text races
    // the label. Wait for the control the press is meant for.
    fireEvent.click(await screen.findByRole("button", { name: "Refresh" }));

    await waitFor(() => expect(screen.getByText("After refresh")).toBeInTheDocument());
    expect(commands.filter((command) => command === "connectors.refresh")).toHaveLength(1);
    expect(commands.filter((command) => command === "connectors.snapshot")).toHaveLength(1);
  });

  it("reads one connector's detail on its own row press and paints it", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) => (command === "connector.detail" ? ({ ok: true, ...detail() } as unknown as Record<string, unknown>) : { ok: true, ...snapshot({ connectors: [row()] }) }),
      (request) => seen.push(request),
    );

    render(<Connectors />);
    await waitFor(() => expect(screen.getByRole("button", { name: "Agentman Skills" })).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "Agentman Skills" }));

    await waitFor(() => expect(screen.getByText("Read permissions")).toBeInTheDocument());
    expect(commands.filter((command) => command === "connector.detail")).toHaveLength(1);
    const request = seen.find((entry) => entry.cmd === "connector.detail");
    expect(request?.connector).toBe("agentman_skills");
    expect(request && "id" in request && request.id !== undefined).toBe(true); // the channel's own ticket
    expect(screen.getByText("Read one · ask")).toBeInTheDocument();
    expect(screen.getByText("Read two · allow")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "https://auth.example.test/authorize" })).toHaveAttribute(
      "rel",
      "noreferrer noopener",
    );
  });

  it("keeps the list and names a refused detail", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    installChannel((command) =>
      command === "connector.detail"
        ? ({ ok: false, error: "the service refused the connector detail" } as unknown as Record<string, unknown>)
        : { ok: true, ...snapshot({ connectors: [row({ name: "Held connector" })] }) },
    );

    render(<Connectors />);
    await waitFor(() => expect(screen.getByRole("button", { name: "Held connector" })).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "Held connector" }));

    await waitFor(() =>
      expect(screen.getByText(/the service refused the connector detail/)).toBeInTheDocument(),
    );
    // A failed detail proves nothing about the list: the row stays.
    expect(screen.getByRole("button", { name: "Held connector" })).toBeInTheDocument();
  });

  it("narrows by the local filter without asking the app anything", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    const commands = installChannel(() => ({
      ok: true,
      ...snapshot({ connectors: [row(), row({ id: "browser", name: "Browser" })] }),
    }));

    render(<Connectors />);
    await waitFor(() => expect(screen.getByText("Browser")).toBeInTheDocument());

    fireEvent.change(screen.getByLabelText("Filter connectors"), { target: { value: "brow" } });

    expect(screen.getByText("Browser")).toBeInTheDocument();
    expect(screen.queryByText("Agentman Skills")).toBeNull();
    expect(commands).toEqual(["connectors.snapshot"]);
  });

  it("says on the page that the surface is read-only", async () => {
    window.__MUSE_BOOT__ = { ...snapshot(), page: "connectors" };
    installChannel(() => ({ ok: true, ...snapshot({ connectors: [row()] }) }));

    render(<Connectors />);
    await waitFor(() => expect(screen.getByText(/Read-only here/)).toBeInTheDocument());
    expect(screen.queryByRole("button", { name: /link|unlink|disconnect/i })).toBeNull();
  });
});
