// The Computer page against the same channel the app speaks: a grant is the
// portal's, the page paints what the portal granted, and the input commands
// carry the numbers the page was told to send -- no window, no portal, no seat.
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Computer } from "./Computer";
import { installChannel } from "./testChannel";

type Held = {
  ok: boolean;
  granted: boolean;
  pending: boolean;
  devices: number;
  pointer: boolean;
  keyboard: boolean;
  bus: boolean;
  sentence: string;
  shot: { width: number; height: number; png: string } | null;
};

const withheld = (over: Partial<Held> = {}): Held => ({
  ok: true,
  granted: false,
  pending: false,
  devices: 0,
  pointer: false,
  keyboard: false,
  bus: true,
  sentence: "",
  shot: null,
  ...over,
});

describe("the Computer page", () => {
  it("opens on no control, and says what a grant is", async () => {
    installChannel(() => withheld());
    render(<Computer />);

    expect(screen.getByRole("heading", { name: "Computer", level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText("No control is granted.")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "Grant control" })).toBeInTheDocument();
  });

  it("answers an asking grant at once and keeps the page usable", async () => {
    let held = withheld();
    installChannel((command) => {
      if (command === "desktop.start") {
        held = withheld({
          pending: true,
          sentence: "The portal is asking for permission…",
        });
      }
      return { ...held };
    });
    render(<Computer />);
    await waitFor(() => screen.getByRole("button", { name: "Grant control" }));

    fireEvent.click(screen.getByRole("button", { name: "Grant control" }));

    // The press is answered now, with the dialog still up: nothing waits on
    // the person deciding, and a second press is shut.
    await waitFor(() => expect(screen.getByRole("button", { name: "Asking…" })).toBeDisabled());
    expect(screen.getByText(/The portal is asking for permission\. Answer its dialog/)).toBeInTheDocument();
    expect(screen.getByText("The portal is asking for permission…")).toBeInTheDocument();
  });

  it("repaints itself when the portal's answer lands", async () => {
    let held = withheld({
      pending: true,
      sentence: "The portal is asking for permission…",
    });
    installChannel(() => ({ ...held }));
    render(<Computer />);
    await waitFor(() => expect(screen.getByRole("button", { name: "Asking…" })).toBeDisabled());

    // The app's nudge is the decision arriving: the page reads again and
    // paints the grant it had no clock to wait for.
    held = withheld({
      granted: true,
      devices: 3,
      pointer: true,
      keyboard: true,
      sentence: "The portal granted pointer and keyboard.",
    });
    await act(async () => {
      window.museDesktopReady?.();
    });

    await waitFor(() =>
      expect(screen.getByText("Granted: pointer and keyboard")).toBeInTheDocument(),
    );
    expect(screen.queryByText(/The portal is asking/)).not.toBeInTheDocument();
  });

  it("grants through the portal and paints only the devices it granted", async () => {
    let held = withheld();
    const commands = installChannel((command) => {
      if (command === "desktop.start") {
        held = withheld({
          granted: true,
          devices: 3,
          pointer: true,
          keyboard: true,
          sentence: "The portal granted pointer and keyboard.",
        });
      }
      return { ...held };
    });
    render(<Computer />);
    await waitFor(() => screen.getByRole("button", { name: "Grant control" }));

    fireEvent.click(screen.getByRole("button", { name: "Grant control" }));

    await waitFor(() => expect(screen.getByText("Granted: pointer and keyboard")).toBeInTheDocument());
    expect(commands).toContain("desktop.start");
    expect(screen.getByText("The portal granted pointer and keyboard.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Pointer left" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Press key" })).toBeInTheDocument();
  });

  it("sends the pointer step and the keysym the page names", async () => {
    let held = withheld({ granted: true, devices: 3, pointer: true, keyboard: true });
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) => {
        if (command === "desktop.pointer") held = { ...held, sentence: "Sent a pointer motion." };
        if (command === "desktop.key") held = { ...held, sentence: "Sent a key press." };
        return { ...held };
      },
      (request) => requests.push(request),
    );
    render(<Computer />);
    await waitFor(() => screen.getByRole("button", { name: "Pointer left" }));

    fireEvent.click(screen.getByRole("button", { name: "Pointer left" }));
    await waitFor(() => expect(screen.getByText("Sent a pointer motion.")).toBeInTheDocument());
    expect(requests.find((request) => request.cmd === "desktop.pointer")).toMatchObject({
      dx: -40,
      dy: 0,
    });

    fireEvent.change(screen.getByLabelText("Keysym"), { target: { value: "65293" } });
    fireEvent.click(screen.getByRole("button", { name: "Press key" }));
    await waitFor(() => expect(screen.getByText("Sent a key press.")).toBeInTheDocument());
    expect(requests.find((request) => request.cmd === "desktop.key")).toMatchObject({
      keysym: 65293,
    });
  });

  it("paints a screenshot as the bytes the portal returned", async () => {
    let held = withheld({ granted: true, devices: 2, pointer: true });
    installChannel((command) => {
      if (command === "desktop.screenshot") {
        held = {
          ...held,
          sentence: "Screen captured at 4×2.",
          shot: { width: 4, height: 2, png: "data:image/png;base64,AAAA" },
        };
      }
      return { ...held };
    });
    render(<Computer />);
    await waitFor(() => screen.getByRole("button", { name: "Take a screenshot" }));

    fireEvent.click(screen.getByRole("button", { name: "Take a screenshot" }));

    await waitFor(() =>
      expect(screen.getByRole("img", { name: "Screen capture, 4 by 2" })).toHaveAttribute(
        "src",
        "data:image/png;base64,AAAA",
      ),
    );
  });

  it("refuses a key that is not a keysym before anything is sent", async () => {
    let held = withheld({ granted: true, devices: 1, keyboard: true });
    const commands = installChannel(() => ({ ...held }));
    render(<Computer />);
    await waitFor(() => screen.getByRole("button", { name: "Press key" }));

    fireEvent.change(screen.getByLabelText("Keysym"), { target: { value: "Return" } });
    fireEvent.click(screen.getByRole("button", { name: "Press key" }));

    expect(await screen.findByText(/A key is a keysym/)).toBeInTheDocument();
    expect(commands).not.toContain("desktop.key");
  });
});
