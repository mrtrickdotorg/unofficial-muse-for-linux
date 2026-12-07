// S2's gate for the Settings page: the page's behaviour against the same
// channel the app speaks, with no window and no account.
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Settings } from "./Settings";
import { installChannel } from "./testChannel";
import type { ProvidersView, SettingsSnapshot, SettingsVoices } from "./types";

const bootPayload = (
  overrides: Partial<SettingsSnapshot> = {},
): SettingsSnapshot & { page: "settings"; voices: SettingsVoices } => ({
  page: "settings",
  link: {
    linked: true,
    interpreter: "/home/phendrick/.local/share/muse/account-bridge/.venv/bin/python",
    session_folder: "/run/user/1002/muse-session",
  },
  updates: {
    appimage: true,
    status: "",
    busy: false,
    staged: false,
    check_label: "Check for updates",
    action_label: null,
  },
  policy: {
    loaded: true,
    rows: [
      { label: "connector_default", value: "always_ask", flip: "auto_allow" },
      { label: "network_default", value: "auto_allow", flip: "always_ask" },
    ],
    connectors: ["calendar"],
    withheld: 2,
    note: null,
  },
  voices: {
    loaded: true,
    voices: [
      {
        id: "avocado_v2:MAI_01",
        name: "Aria",
        description: "Feminine, American, Friendly, Warm",
        gender: "Feminine",
        accent: "American",
        tone: "Warm",
      },
      {
        id: "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k",
        name: "Gentle Snowdrift",
        description: "Feminine, American, Gentle",
        gender: "Feminine",
        accent: "American",
        tone: "Gentle",
      },
    ],
    suggested: [
      { id: "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k", name: "Gentle Snowdrift" },
    ],
    current: {
      voice_id: "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k",
      voice_name: "Gentle Snowdrift",
      sample_line: "Hi, I'm Lotus. This is a quick preview of how I sound.",
      source: "stored",
    },
    note: null,
  },
  ...overrides,
});

// The providers' sheet: the three local servers and the five keyed tiers,
// with `configured` naming the ones that hold a key in the app's process.
// No row has a field for the key itself.
const providersView = (
  configured: Record<string, boolean> = {},
  selected: string | null = null,
): ProvidersView => ({
  providers: [
    { id: "ollama", label: "Ollama", keyed: false, configured: true },
    { id: "llama_cpp", label: "llama.cpp", keyed: false, configured: true },
    { id: "lm_studio", label: "LM Studio", keyed: false, configured: true },
    { id: "groq", label: "Groq", keyed: true, configured: Boolean(configured.groq) },
    {
      id: "openrouter",
      label: "OpenRouter",
      keyed: true,
      configured: Boolean(configured.openrouter),
    },
    {
      id: "cloudflare_workers_ai",
      label: "Cloudflare Workers AI",
      keyed: true,
      configured: Boolean(configured.cloudflare_workers_ai),
    },
    { id: "gemini", label: "Gemini", keyed: true, configured: Boolean(configured.gemini) },
    { id: "cohere", label: "Cohere", keyed: true, configured: Boolean(configured.cohere) },
  ],
  selected,
});

const policyRows = () => document.querySelectorAll(".policy-row").length;

/// Muse 14.1's panes, in the client's own order: the page shows one at a time,
/// so a test opens the pane it is about instead of assuming a long page.
const PANE_NAMES = [
  "Account",
  "Activity",
  "General",
  "Identity",
  "Media",
  "Models",
  "Notifications",
  "Privacy",
  "Spaces",
  "Voice",
];

const openPane = (name: string) => {
  fireEvent.click(screen.getByRole("button", { name }));
};

describe("the Settings web page", () => {
  it("opens on the link, updater and policy the native pages hold", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    expect(screen.getByRole("heading", { name: "Settings", level: 1 })).toBeInTheDocument();
    expect(
      screen.getByText("/home/phendrick/.local/share/muse/account-bridge/.venv/bin/python"),
    ).toBeInTheDocument();
    expect(screen.getByText("/run/user/1002/muse-session")).toBeInTheDocument();
    // The policy rows live on the General pane; opening it asks nothing.
    openPane("General");
    expect(
      screen.getByText("connector_default"),
    ).toBeInTheDocument();
    expect(screen.getByText("always_ask")).toBeInTheDocument();
    // A flippable row carries its own press, offering the word the app's own
    // table would accept -- never a word the page chose.
    expect(screen.getByRole("button", { name: "Set to auto_allow" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Set to always_ask" })).toBeInTheDocument();
    expect(screen.getByText("2 setting(s) the service withheld.")).toBeInTheDocument();
    // Two settings rows plus the connector row the panel names.
    expect(policyRows()).toBe(3);
    expect(commands).toEqual(["settings.snapshot"]);
  });

  it("says where updates come from and offers the card's own press", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    openPane("General");
    expect(
      screen.getByText("Updates come from the rolling AppImage release."),
    ).toBeInTheDocument();
    // The page offers the same press the native card does, in its own words,
    // and nothing while there is nothing to take.
    fireEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    await waitFor(() => expect(commands).toContain("update.check"));
    expect(screen.queryByRole("button", { name: /download update|restart to update/i })).not.toBeInTheDocument();
    // The link is this window's to clear: the app's own press, offered here
    // rather than left on the native page.
    openPane("Account");
    expect(screen.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
  });

  it("names a staged update and the restart it is waiting for", async () => {
    const held = bootPayload({
      updates: {
        appimage: true,
        status: "",
        busy: false,
        staged: true,
        check_label: "Check for updates",
        action_label: "Restart to update",
      },
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    // The app's own line, with nothing appended: the staged state is named by
    // the button the page offers, as the native card does.
    openPane("General");
    expect(
      screen.getByText("Updates come from the rolling AppImage release."),
    ).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Restart to update" }));
    await waitFor(() => expect(commands).toContain("update.install"));
  });

  it("keeps the updater's own words when it has a status", async () => {
    const held = bootPayload({
      updates: {
        appimage: false,
        status: "Up to date (build 62ce6e3).",
        busy: false,
        staged: false,
        check_label: "Check for updates",
        action_label: null,
      },
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    openPane("General");
    expect(screen.getByText("Up to date (build 62ce6e3).")).toBeInTheDocument();
  });

  it("does not read an unlinked clone as a failed one", async () => {
    const held = bootPayload({
      link: { linked: false, interpreter: "", session_folder: "" },
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    expect(
      screen.getByText(/No saved link\. The app is on its sign-in surface/),
    ).toBeInTheDocument();
    expect(screen.queryByText("Interpreter")).not.toBeInTheDocument();
  });

  it("names an unread policy instead of claiming there is none", async () => {
    const held = bootPayload({
      policy: { loaded: false, rows: [], connectors: [], withheld: 0, note: null },
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    openPane("General");
    expect(
      screen.getByText(/has not read policy settings in this session/),
    ).toBeInTheDocument();
    expect(screen.queryByText("No policy settings.")).not.toBeInTheDocument();
    expect(policyRows()).toBe(0);
  });

  it("re-asks when the app's paint says the policy landed", async () => {
    window.__MUSE_BOOT__ = undefined;
    const unread = bootPayload({
      policy: { loaded: false, rows: [], connectors: [], withheld: 0, note: null },
    });
    const loaded = bootPayload();
    let answers = 0;
    const commands = installChannel(() => {
      answers += 1;
      return answers === 1 ? { ok: true, ...unread } : { ok: true, ...loaded };
    });

    render(<Settings />);

    openPane("General");
    expect(await screen.findByText(/has not read policy settings/)).toBeInTheDocument();
    // One read on open: an unread policy is a state to show, not a reason to
    // poll, so the page registers the hook the app's paint calls instead.
    await waitFor(() => expect(typeof window.musePolicyReady).toBe("function"));
    expect(commands.filter((command) => command === "settings.snapshot")).toHaveLength(1);

    // The chat panel's read lands; the native paint says so, and only now does
    // the page ask again -- no timer decided this.
    act(() => window.musePolicyReady?.());
    expect(await screen.findByText("connector_default")).toBeInTheDocument();
    expect(screen.queryByText(/has not read policy settings/)).not.toBeInTheDocument();
    expect(commands.filter((command) => command === "settings.snapshot")).toHaveLength(2);
  });

  it("re-reads the updater when the app says its answer landed", async () => {
    window.__MUSE_BOOT__ = undefined;
    const busy = bootPayload({
      updates: {
        appimage: true,
        status: "Checking for updates…",
        busy: true,
        staged: false,
        check_label: "Check for updates",
        action_label: null,
      },
    });
    const settled = bootPayload({
      updates: {
        appimage: true,
        status: "This build is up to date.",
        busy: false,
        staged: false,
        check_label: "Check for updates",
        action_label: null,
      },
    });
    let answers = 0;
    const commands = installChannel(() => {
      answers += 1;
      return answers === 1 ? { ok: true, ...busy } : { ok: true, ...settled };
    });

    render(<Settings />);

    // A press answers before the worker does: the page opens on the app's
    // "busy" answer and would otherwise sit on it. The line is the app's own
    // status, word for word -- the page adds no "checking now" clause the
    // native card does not have.
    openPane("General");
    expect(
      await screen.findByText("Checking for updates…"),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Checking now/)).not.toBeInTheDocument();
    await waitFor(() => expect(typeof window.museUpdatesReady).toBe("function"));

    act(() => window.museUpdatesReady?.());

    expect(await screen.findByText("This build is up to date.")).toBeInTheDocument();
    expect(commands.filter((command) => command === "settings.snapshot")).toHaveLength(2);
  });

  it("takes its nudge hook away when the window closes", async () => {
    window.__MUSE_BOOT__ = undefined;
    installChannel(() => ({ ok: true, ...bootPayload() }));

    const { unmount } = render(<Settings />);
    await waitFor(() => expect(typeof window.musePolicyReady).toBe("function"));

    unmount();
    // A closed page leaves nothing for a later paint to call.
    expect(window.musePolicyReady).toBeUndefined();
    expect(window.museUpdatesReady).toBeUndefined();
  });

  it("flips a row through the app's route, one write per press", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      () => ({ ok: true, ...held }),
      (request) => seen.push(request),
      40,
    );

    render(<Settings />);

    openPane("General");
    fireEvent.click(await screen.findByRole("button", { name: "Set to auto_allow" }));
    // While the app has not answered, the press has become a wait: the whole
    // policy section is one settings change at a time, as the panel's ticket is.
    expect(screen.getByRole("button", { name: "Setting…" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Setting…" }));
    expect(screen.getByRole("button", { name: "Set to always_ask" })).toBeDisabled();

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Set to auto_allow" })).toBeEnabled(),
    );
    expect(commands.filter((command) => command === "settings.policy.set")).toHaveLength(1);
    // The row's own label and value travel, not the word the page offered.
    expect(seen.find((request) => request.cmd === "settings.policy.set")).toMatchObject({
      label: "connector_default",
      value: "always_ask",
    });
  });

  it("prints the app's own sentence when a flip is refused", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "settings.policy.set"
        ? { ok: false, error: "Another settings change is already in flight." }
        : { ok: true, ...held },
    );

    render(<Settings />);

    openPane("General");
    fireEvent.click(await screen.findByRole("button", { name: "Set to auto_allow" }));
    expect(
      await screen.findByText("Another settings change is already in flight."),
    ).toBeInTheDocument();
    // The row is unchanged: the page never predicts the service's answer.
    expect(screen.getByRole("button", { name: "Set to auto_allow" })).toBeEnabled();
  });

  it("resets a connector on the second press and sends the one name", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) =>
        command === "settings.connector.reset" ? { ok: true } : { ok: true, ...held },
      (request) => seen.push(request),
    );

    render(<Settings />);

    // The first press arms the row, the native panel's own rule; nothing is
    // written yet.
    openPane("General");
    fireEvent.click(await screen.findByRole("button", { name: "Reset" }));
    expect(screen.getByRole("button", { name: "Confirm reset" })).toBeInTheDocument();
    expect(commands).not.toContain("settings.connector.reset");

    fireEvent.click(screen.getByRole("button", { name: "Confirm reset" }));
    await waitFor(() => expect(commands).toContain("settings.connector.reset"));
    expect(seen.find((request) => request.cmd === "settings.connector.reset")).toMatchObject({
      connector: "calendar",
    });
  });

  it("reports the policy read's own failure rather than an empty panel", async () => {
    const held = bootPayload({
      policy: {
        loaded: false,
        rows: [],
        connectors: [],
        withheld: 0,
        note: "Link your account first.",
      },
    });
    window.__MUSE_BOOT__ = held;
    installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    openPane("General");
    expect(screen.getByText("Link your account first.")).toBeInTheDocument();
  });

  it("reports a refused snapshot instead of painting a stale one", async () => {
    window.__MUSE_BOOT__ = undefined;
    installChannel(() => ({ ok: false, error: "the settings read went away" }));

    render(<Settings />);

    expect(
      await screen.findByText(/Command failed: the settings read went away/),
    ).toBeInTheDocument();
    expect(screen.queryByText("Interpreter")).not.toBeInTheDocument();
  });

  // Sign-out is one press on the app's own route: the page does not clear a
  // link itself, and it does not paint the signed-in state as gone before the
  // app has done it.
  it("signs out with one press of the app's own command", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    const press = await screen.findByRole("button", { name: "Sign out" });
    fireEvent.click(press);
    fireEvent.click(press);

    await waitFor(() => expect(commands).toContain("settings.sign_out"));
    expect(commands.filter((command) => command === "settings.sign_out")).toHaveLength(1);
  });

  it("prints a refused sign-out and keeps the link it still has", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    installChannel((command) =>
      command === "settings.sign_out"
        ? { ok: false, error: "Cannot clear the saved link: Permission denied" }
        : { ok: true, ...held },
    );

    render(<Settings />);

    fireEvent.click(await screen.findByRole("button", { name: "Sign out" }));

    expect(
      await screen.findByText("Cannot clear the saved link: Permission denied"),
    ).toBeInTheDocument();
    expect(screen.getByText(/muse\/account-bridge/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sign out" })).toBeEnabled();
  });

  it("shows the account's voice, its suggestions and the whole inventory", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);

    // The voice inventory is the Voice pane's, and opening the pane is the
    // press that re-reads it: one request.
    openPane("Voice");
    expect(
      screen.getByRole("heading", { name: "Voice", level: 2 }),
    ).toBeInTheDocument();
    expect(screen.getByText("Current voice")).toBeInTheDocument();
    expect(
      screen.getByText("Hi, I'm Lotus. This is a quick preview of how I sound."),
    ).toBeInTheDocument();
    expect(screen.getByText("Suggested")).toBeInTheDocument();
    // The list is the service's count, not a number this page chose.
    expect(screen.getByText("2 voice(s).")).toBeInTheDocument();
    expect(screen.getByText("Aria")).toBeInTheDocument();
    expect(screen.getByText("Feminine, American, Friendly, Warm")).toBeInTheDocument();
    // The suggested row and the current row both carry the service's name.
    expect(screen.getAllByText(/Gentle Snowdrift/).length).toBeGreaterThan(0);
    expect(commands).toEqual(["settings.snapshot", "settings.voices"]);
  });

  it("narrows the inventory locally, without asking the app", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const commands = installChannel(() => ({ ok: true, ...held }));

    render(<Settings />);
    openPane("Voice");
    await waitFor(() => expect(screen.getByText("2 voice(s).")).toBeInTheDocument());

    fireEvent.change(screen.getByLabelText("Filter voices"), {
      target: { value: "aria" },
    });

    expect(await screen.findByText("1 of 2 voice(s).")).toBeInTheDocument();
    expect(screen.getByText("Aria")).toBeInTheDocument();
    expect(screen.queryByText("Feminine, American, Gentle")).not.toBeInTheDocument();
    // Narrowing is this window's own work: no command goes out for it.
    expect(commands).toEqual(["settings.snapshot", "settings.voices"]);
  });

  it("re-reads the inventory through the app's own route", async () => {
    const held = bootPayload();
    window.__MUSE_BOOT__ = held;
    const reread = bootPayload({
      voices: {
        loaded: true,
        voices: [held.voices.voices[0]],
        suggested: [],
        current: {
          voice_id: "avocado_v2:MAI_01",
          voice_name: "Aria",
          sample_line: "Hi, I'm Aria.",
          source: "stored",
        },
        note: null,
      },
    });
    let calls = 0;
    const commands = installChannel(() => {
      calls += 1;
      // The page's own open, then the Voice pane's press, still see the held
      // inventory; the refresh press is the one that reads again.
      return calls <= 2 ? { ok: true, ...held } : { ok: true, ...reread };
    });

    render(<Settings />);
    openPane("Voice");
    await waitFor(() => expect(screen.getByText("2 voice(s).")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "Refresh voices" }));

    expect(await screen.findByText("1 voice(s).")).toBeInTheDocument();
    expect(screen.getByText("Hi, I'm Aria.")).toBeInTheDocument();
    // One read goes out for one press, and nothing else does.
    expect(commands).toEqual([
      "settings.snapshot",
      "settings.voices",
      "settings.voices",
    ]);
  });

  it("names an unread inventory instead of claiming there are no voices", async () => {
    window.__MUSE_BOOT__ = undefined;
    installChannel(() => ({
      ok: true,
      ...bootPayload({
        voices: {
          loaded: false,
          voices: [],
          suggested: [],
          current: null,
          note: "The service did not answer the voice list.",
        },
      }),
    }));

    render(<Settings />);
    openPane("Voice");

    expect(
      await screen.findByText("The service did not answer the voice list."),
    ).toBeInTheDocument();
    // An unread inventory is not an empty one.
    expect(screen.queryByText("0 voice(s).")).not.toBeInTheDocument();
  });

  it("reads the wallet on its own press and prints the app's sentence", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel((command) =>
      command === "settings.billing"
        ? {
            ok: true,
            payment_methods: [
              {
                name: "Stripe Link",
                method: "stripe_link",
                credentials: ["card", "shared_payment_token"],
              },
            ],
            sentence:
              "1 payment method(s)\nStripe Link (stripe_link): card, shared_payment_token",
          }
        : { ok: true, ...bootPayload() },
    );

    render(<Settings />);
    // Nothing in the boot snapshot carries the wallet, so the page says it
    // has not read it rather than painting an empty list.
    expect(
      await screen.findByText(
        "This page has not read the account's payment methods yet, so it is not claiming there are none.",
      ),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Read payment methods" }));

    expect(await screen.findByText("Stripe Link")).toBeInTheDocument();
    expect(screen.getByText(/1 payment method\(s\)/)).toBeInTheDocument();
    expect(screen.getByText("stripe_link")).toBeInTheDocument();
    // One press, one read of the wallet: nothing else goes out.
    expect(commands).toEqual(["settings.snapshot", "settings.billing"]);
  });

  it("prints a wallet refusal instead of an empty method list", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    installChannel((command) =>
      command === "settings.billing"
        ? { ok: false, error: "forbidden" }
        : { ok: true, ...bootPayload() },
    );

    render(<Settings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Read payment methods" }),
    );

    expect(await screen.findByText("forbidden")).toBeInTheDocument();
    // A refused read is not a wallet with no methods in it.
    expect(screen.queryByText(/payment method\(s\)/)).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "This page has not read the account's payment methods yet, so it is not claiming there are none.",
      ),
    ).toBeInTheDocument();
  });

  // The not-yet-read state is the pane's own honesty: until the press's answer
  // lands the line says so, the answer replaces it, and the press asked once.
  it("says a route-backed pane has not read yet until its answer lands", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel(
      (command) => {
        if (command === "settings.snapshot") return { ok: true, ...bootPayload() };
        // The probe's line is its own answer, never the account line's: the
        // two strings would otherwise land on the same page twice.
        if (command === "settings.local_servers")
          return { ok: true, line: "read settings.local_servers" };
        return { ok: true, line: "read settings.models" };
      },
      undefined,
      (command) => (command === "settings.models" ? 40 : 0),
    );

    render(<Settings />);
    await waitFor(() => expect(commands).toEqual(["settings.snapshot"]));
    // Account is the pane the page opens on, and it says it has not read yet
    // until its press answers -- the native page's own starting label.
    expect(screen.getByText("Not read yet.")).toBeInTheDocument();
    openPane("Models");
    expect(screen.getByText("Not read yet.")).toBeInTheDocument();
    expect(await screen.findByText("read settings.models")).toBeInTheDocument();
    expect(screen.queryByText("Not read yet.")).not.toBeInTheDocument();
    expect(commands.filter((seen) => seen === "settings.models")).toHaveLength(1);
  });

  // The Freebuff card is a handoff, not a model row: one press sends one
  // `freebuff.open`, and the page paints the app's own sentence rather than
  // wording an outcome itself.
  it("hands the Freebuff press to the app and paints its sentence", async () => {
    const held = bootPayload({
      freebuff_note: "Freebuff's free tier runs inside Freebuff's own product.",
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel((command) =>
      command === "settings.snapshot"
        ? { ok: true, ...held }
        : command === "settings.models"
          ? { ok: true, line: "read settings.models" }
          : { ok: true, where: "browser", sentence: "Opened freebuff.com/chat in your browser." },
    );

    render(<Settings />);
    await waitFor(() => expect(commands).toEqual(["settings.snapshot"]));
    openPane("Models");
    expect(
      screen.getByText("Freebuff's free tier runs inside Freebuff's own product."),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Freebuff chat" }));
    expect(
      await screen.findByText("Opened freebuff.com/chat in your browser."),
    ).toBeInTheDocument();
    expect(commands.filter((seen) => seen === "freebuff.open")).toHaveLength(1);
  });

  // The Models pane paints the app's second, additive line too: the loopback
  // probe's sentence comes from its own read, so the shell names a local model
  // server exactly as the native pane does, and the account's own picker is
  // neither re-read nor changed.
  it("paints the local model server line under the account's model line", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel((command) => {
      if (command === "settings.snapshot") return { ok: true, ...bootPayload() };
      if (command === "settings.local_servers")
        return {
          ok: true,
          line: "Local model server(s) listening: Ollama (11434)",
        };
      return { ok: true, line: "Selected Auto (auto/auto); 1 listed" };
    });

    render(<Settings />);
    await waitFor(() => expect(commands).toEqual(["settings.snapshot"]));
    openPane("Models");
    expect(
      await screen.findByText("Selected Auto (auto/auto); 1 listed"),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(
        "Local model server(s) listening: Ollama (11434)",
      ),
    ).toBeInTheDocument();
    expect(commands.filter((seen) => seen === "settings.models")).toHaveLength(1);
    expect(
      commands.filter((seen) => seen === "settings.local_servers"),
    ).toHaveLength(1);
  });

  // The providers' sheet: a key typed here goes to the app, is held in its
  // process only, and is never painted back -- the box is cleared on the
  // answer and the row names the provider, never the secret.
  it("holds a typed provider key without painting it back", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) => {
        if (command === "settings.snapshot") return { ok: true, ...bootPayload() };
        if (command === "settings.local_servers")
          return { ok: true, line: "No local model server is listening" };
        if (command === "settings.models")
          return { ok: true, line: "Selected Auto (auto/auto); 1 listed" };
        if (command === "providers.snapshot") return { ok: true, providers: providersView() };
        if (command === "providers.key")
          return { ok: true, providers: providersView({ groq: true }) };
        if (command === "providers.clear")
          return { ok: true, providers: providersView() };
        return { ok: true, line: "not read" };
      },
      (request) => seen.push(request),
    );

    render(<Settings />);
    await waitFor(() => expect(commands).toEqual(["settings.snapshot"]));
    openPane("Models");
    expect(
      await screen.findByText("No provider key is held in this process yet."),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Key"), {
      target: { value: "gsk_page_secret" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Hold key" }));
    expect(
      await screen.findByText("A key is held in this process for: Groq."),
    ).toBeInTheDocument();
    expect(
      seen.find((request) => request.cmd === "providers.key"),
    ).toMatchObject({ provider: "groq", key: "gsk_page_secret" });
    // The box is cleared on the answer, so nothing on the page shows it.
    expect(screen.queryByDisplayValue("gsk_page_secret")).not.toBeInTheDocument();
    expect(document.body.textContent).not.toContain("gsk_page_secret");

    fireEvent.click(screen.getByRole("button", { name: "Clear key" }));
    expect(
      await screen.findByText("No provider key is held in this process yet."),
    ).toBeInTheDocument();
  });

  // A provider is a third model source beside the account's own picker: the
  // choice sends one command of its own, and the account's `model.set` path is
  // never touched by it.
  it("chooses a provider beside the account's model", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const commands = installChannel((command) => {
      if (command === "settings.snapshot") return { ok: true, ...bootPayload() };
      if (command === "settings.local_servers")
        return { ok: true, line: "No local model server is listening" };
      if (command === "settings.models")
        return { ok: true, line: "Selected Auto (auto/auto); 1 listed" };
      if (command === "providers.snapshot") return { ok: true, providers: providersView() };
      if (command === "providers.select")
        return { ok: true, providers: providersView({}, "ollama") };
      return { ok: true, line: "not read" };
    });

    render(<Settings />);
    openPane("Models");
    fireEvent.change(await screen.findByLabelText("Use"), {
      target: { value: "ollama" },
    });
    await waitFor(() => expect(commands).toContain("providers.select"));
    // The account's own picker stays exactly as it was.
    expect(commands).not.toContain("model.set");
  });

  // Muse 14.1's Settings is ten panes. Each one is reachable here; the six
  // with a route behind them read it on the press that opens them, exactly
  // once, and the four without one print the table's reason and ask nothing.
  it("lists the client's ten panes and reads each one once per press", async () => {
    window.__MUSE_BOOT__ = bootPayload();
    const paneNote =
      "No route in the pinned 258-route table: the service exposes no account setting for this pane.";
    const commands = installChannel((command) => {
      if (command === "settings.voices")
        return { ok: true, ...bootPayload(), line: "2 voice(s) listed" };
      if (command === "settings.snapshot") return { ok: true, ...bootPayload() };
      return { ok: true, line: `read ${command}` };
    });

    render(<Settings />);
    await waitFor(() => expect(commands).toEqual(["settings.snapshot"]));
    for (const name of PANE_NAMES) {
      expect(screen.getByRole("button", { name })).toBeInTheDocument();
    }

    const routeBacked: [string, string][] = [
      ["Account", "settings.account"],
      ["Activity", "settings.activity"],
      ["Identity", "settings.identity"],
      ["Models", "settings.models"],
      ["Spaces", "settings.spaces"],
      ["Voice", "settings.voices"],
    ];
    for (const [label, command] of routeBacked) {
      const before = commands.filter((seen) => seen === command).length;
      openPane(label);
      await waitFor(() =>
        expect(commands.filter((seen) => seen === command)).toHaveLength(before + 1),
      );
      expect(
        screen.getByRole("heading", { name: label, level: 2 }),
      ).toBeInTheDocument();
      if (command === "settings.voices") {
        // The voice line is the app's, byte for byte: the page prints the
        // sentence its answer carried rather than rebuilding one.
        expect(await screen.findByText("2 voice(s) listed")).toBeInTheDocument();
      }
    }
    // The Account pane paints the line the app projected, not a payload.
    openPane("Account");
    expect(await screen.findByText("read settings.account")).toBeInTheDocument();

    for (const label of ["General", "Media", "Notifications", "Privacy"]) {
      const before = commands.length;
      openPane(label);
      expect(
        screen.getByRole("heading", { name: label, level: 2 }),
      ).toBeInTheDocument();
      expect(screen.getByText(paneNote)).toBeInTheDocument();
      // A pane with no route asks nothing: no command, no toggle.
      expect(commands).toHaveLength(before);
    }
  });

  it("opens the extension's page and paints the app's answer", async () => {
    const held = bootPayload({
      extension_title: "Get the Muse Chrome extension",
      extension_note: "The extension lives in your browser, and Muse installs it from its own page.",
      extension_url: "https://muse.ai/chrome-extension",
    });
    window.__MUSE_BOOT__ = held;
    const commands = installChannel((command) =>
      command === "handoff.extension"
        ? {
            ok: true,
            url: "https://muse.ai/chrome-extension",
            sentence: "Opened the Chrome extension page in your browser.",
          }
        : { ok: true, ...held },
    );

    render(<Settings />);
    openPane("General");
    // The heading is the app's own title, carried in the snapshot.
    expect(
      screen.getByRole("heading", { name: "Get the Muse Chrome extension", level: 2 }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open extension page" }));

    expect(
      await screen.findByText("Opened the Chrome extension page in your browser."),
    ).toBeInTheDocument();
    expect(commands).toContain("handoff.extension");
  });

  it("sends a pasted invite code and paints the refusal in the app's words", async () => {
    const held = bootPayload({
      invite_note: "An invite is redeemed on Muse's own site.",
    });
    window.__MUSE_BOOT__ = held;
    const seen: Record<string, unknown>[] = [];
    const commands = installChannel(
      (command) =>
        command === "handoff.invite"
          ? {
              ok: false,
              url: null,
              sentence:
                "An invite code carries only letters, digits, dashes and underscores.",
              error:
                "An invite code carries only letters, digits, dashes and underscores.",
            }
          : { ok: true, ...held },
      (request) => seen.push(request),
    );

    render(<Settings />);
    openPane("Account");
    fireEvent.change(screen.getByLabelText("Invite code"), {
      target: { value: "two words" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Redeem invite" }));

    expect(await screen.findByText(/letters, digits/)).toBeInTheDocument();
    expect(commands).toContain("handoff.invite");
    // The paste travels as typed; the app, not the page, decides what a code is.
    expect(seen.find((request) => request.cmd === "handoff.invite")).toMatchObject({
      code: "two words",
    });
  });
});
