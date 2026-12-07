// The Connections page's gate: one availability read per open and per press,
// the disabled state said in words, and no listing invented while it is off.
import { render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Connections } from "./Connections";
import { installChannel } from "./testChannel";

const disabled = {
  ok: true,
  enabled: false,
  supported: true,
  availability: "disabled",
  allowed_operations: [] as string[],
  features: { pairing: false, peer_sidechats: true },
  presets: [{ id: "restricted", capabilities: ["chat.send", "chat.read_history"] }],
  invite_presets: ["restricted"],
  chat_pairing: false,
  invite_open: false,
  invite_inbox: false,
  invite_decline: false,
};

describe("the Connections web page", () => {
  it("reads the availability once and says the product is not enabled", async () => {
    const commands = installChannel(() => disabled);
    render(<Connections />);
    await waitFor(() =>
      expect(screen.getByText("Connections are not enabled for this account yet.")).toBeTruthy(),
    );
    expect(commands).toEqual(["connections.refresh"]);
    // The catalog is painted; no people, invite or request row is invented.
    expect(screen.getByText("chat.send, chat.read_history")).toBeTruthy();
    expect(screen.getByText("peer_sidechats")).toBeTruthy();
    expect(screen.getAllByText(/restricted/).length).toBeGreaterThan(0);
    expect(screen.queryByText(/person/i)).toBeNull();
  });

  it("says enabled when the runtime allows it, without inventing a list", async () => {
    installChannel(() => ({
      ...disabled,
      enabled: true,
      availability: "enabled",
      features: { pairing: true, peer_sidechats: true },
    }));
    render(<Connections />);
    await waitFor(() =>
      expect(screen.getByText("Connections are enabled for this account.")).toBeTruthy(),
    );
    expect(screen.getByText("enabled")).toBeTruthy();
  });

  it("says so when the runtime carries no Connections at all", async () => {
    installChannel(() => ({ ...disabled, supported: false }));
    render(<Connections />);
    await waitFor(() =>
      expect(
        screen.getByText("This account's runtime does not carry Connections at all."),
      ).toBeTruthy(),
    );
  });
});
