// The Shared Agents page's gate: one catalog read per open and per press, the
// unsupported state said in words, and no agent invented.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SharedAgents } from "./SharedAgents";
import { installChannel } from "./testChannel";

const catalog = {
  ok: true,
  supported: true,
  version: 1,
  features: ["shared_agents", "canonical_sessions"],
  agents: [
    {
      id: "sa-1",
      name: "Researcher",
      description: "Reads papers and keeps notes.",
      state: "running",
      avatar: "owner_identity",
      accent: "teal",
      created_at_ms: 1700000000000,
    },
    {
      id: "sa-2",
      name: "Planner",
      description: "",
      state: "archived",
      avatar: "none",
      accent: "blue",
      created_at_ms: 0,
    },
  ],
};

describe("the Shared Agents web page", () => {
  it("reads the catalog once and paints the rows the service returned", async () => {
    const commands = installChannel(() => catalog);
    render(<SharedAgents />);
    await waitFor(() => expect(screen.getByText("Researcher")).toBeTruthy());
    expect(commands).toEqual(["shared_agents.refresh"]);
    expect(screen.getByText("Reads papers and keeps notes.")).toBeTruthy();
    expect(screen.getByText("Running")).toBeTruthy();
    expect(screen.getByText("No description.")).toBeTruthy();
    expect(screen.getByText("Archived")).toBeTruthy();
    // Read-only: the page offers no create, edit or share press.
    expect(screen.queryByRole("button", { name: /^(create|edit|share with)/i })).toBeNull();
  });

  it("reads one definition per press and paints its instructions and scope", async () => {
    const definition = {
      ok: true,
      shared_agent_id: "sa-1",
      instructions: "Read papers and cite them.",
      scope: [
        { kind: "space", mode: "snapshot", name: "Research notes", summary: "The folder" },
        { kind: "goal", mode: "live", name: "Ship parity", summary: "" },
      ],
      capability_count: 1,
    };
    const requests: Record<string, unknown>[] = [];
    const commands = installChannel(
      (cmd) => (cmd === "shared_agents.definition" ? definition : catalog),
      (request) => requests.push(request),
    );
    render(<SharedAgents />);
    await waitFor(() => expect(screen.getByText("Researcher")).toBeTruthy());
    fireEvent.click(screen.getAllByRole("button", { name: "Show scope" })[0]);
    await waitFor(() => expect(screen.getByText("Read papers and cite them.")).toBeTruthy());
    expect(commands).toEqual(["shared_agents.refresh", "shared_agents.definition"]);
    // The row's own id travels as `agent_id`; `id` belongs to the channel.
    expect(requests[1]).toMatchObject({ cmd: "shared_agents.definition", agent_id: "sa-1" });
    expect(screen.getByText(/Research notes/)).toBeTruthy();
    expect(screen.getByText(/Ship parity/)).toBeTruthy();
    expect(screen.getByText(/1 named capability/)).toBeTruthy();
    // No write press exists: the scope is shown, nothing is created or shared.
    expect(screen.queryByRole("button", { name: /^(create|edit|save|revoke|share with)/i })).toBeNull();
  });

  it("closes an open definition without reading again", async () => {
    const commands = installChannel((cmd) =>
      cmd === "shared_agents.definition"
        ? { ok: true, shared_agent_id: "sa-1", instructions: "I", scope: [], capability_count: 0 }
        : catalog,
    );
    render(<SharedAgents />);
    await waitFor(() => expect(screen.getByText("Researcher")).toBeTruthy());
    fireEvent.click(screen.getAllByRole("button", { name: "Show scope" })[0]);
    await waitFor(() => expect(screen.getByText("Hide scope")).toBeTruthy());
    fireEvent.click(screen.getByText("Hide scope"));
    await waitFor(() => expect(screen.queryByText("Instructions")).toBeNull());
    expect(commands).toEqual(["shared_agents.refresh", "shared_agents.definition"]);
  });


  it("reads one agent's shares per press and paints their states", async () => {
    const shares = {
      ok: true,
      shared_agent_id: "sa-1",
      definition_locked: true,
      can_create_share: false,
      has_more: false,
      shares: [
        { id: "sh-1", state: "active", created_at_ms: 1700000000000 },
        { id: "sh-2", state: "pending", created_at_ms: 1700000000000 },
      ],
    };
    const requests: Record<string, unknown>[] = [];
    const commands = installChannel(
      (cmd) => (cmd === "shared_agents.shares" ? shares : catalog),
      (request) => requests.push(request),
    );
    render(<SharedAgents />);
    await waitFor(() => expect(screen.getByText("Researcher")).toBeTruthy());
    fireEvent.click(screen.getAllByRole("button", { name: "Shares" })[0]);
    await waitFor(() => expect(screen.getByText("active")).toBeTruthy());
    expect(commands).toEqual(["shared_agents.refresh", "shared_agents.shares"]);
    expect(requests[1]).toMatchObject({ cmd: "shared_agents.shares", agent_id: "sa-1" });
    expect(screen.getByText("pending")).toBeTruthy();
    expect(
      screen.getByText("The definition cannot change while shares exist."),
    ).toBeTruthy();
    expect(
      screen.getByText("Creating a share is not available for this account."),
    ).toBeTruthy();
    // Read-only: no share or revoke press exists.
    expect(screen.queryByRole("button", { name: /^(share with|revoke|create share)/i })).toBeNull();
  });

  it("says nothing is shared rather than painting an empty list", async () => {
    installChannel((cmd) =>
      cmd === "shared_agents.shares"
        ? {
            ok: true,
            shared_agent_id: "sa-1",
            definition_locked: false,
            can_create_share: true,
            has_more: false,
            shares: [],
          }
        : catalog,
    );
    render(<SharedAgents />);
    await waitFor(() => expect(screen.getByText("Researcher")).toBeTruthy());
    fireEvent.click(screen.getAllByRole("button", { name: "Shares" })[0]);
    await waitFor(() => expect(screen.getByText("Nothing is shared yet.")).toBeTruthy());
  });

  it("says the surface is unavailable without inventing an error", async () => {
    installChannel(() => ({ ...catalog, supported: false, agents: [] }));
    render(<SharedAgents />);
    await waitFor(() =>
      expect(
        screen.getByText("This account's Muse does not offer Shared Agents yet."),
      ).toBeTruthy(),
    );
  });

  it("says the account holds none rather than painting a blank page", async () => {
    installChannel(() => ({ ...catalog, agents: [] }));
    render(<SharedAgents />);
    await waitFor(() =>
      expect(screen.getByText("This account holds no shared agents yet.")).toBeTruthy(),
    );
  });
});
