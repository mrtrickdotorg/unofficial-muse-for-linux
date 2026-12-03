// The Browser page: the address bar is normalised here, the window is asked
// only for http(s), and the four history controls stay shut until the window
// says it is open. No window, no Tauri, no network.
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Browser } from "./Browser";
import { installChannel } from "./testChannel";

const closed = { ok: true, open: false, url: "" };

describe("the Browser page", () => {
  it("opens on a closed window and offers the bar", () => {
    installChannel(() => closed);
    render(<Browser />);

    expect(screen.getByRole("heading", { name: "Browser", level: 1 })).toBeInTheDocument();
    expect(screen.getByLabelText("Address")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Back" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Open" })).toBeEnabled();
  });

  // The address bar has to stay a real text field: WebKitGTK's own AT-SPI tree
  // registers only `Text` on HTML text fields and no `EditableText` (its
  // accessibility/atspi sources have no editable-text object), and a Gtk.Entry
  // is the only control that serves one. What is ours to keep is the role: an
  // editable input, not a read-only field or a div that happens to hold text.
  it("keeps the address bar a plain, editable text input", () => {
    installChannel(() => closed);
    render(<Browser />);

    const field = screen.getByLabelText("Address");
    expect(field).toBeInstanceOf(HTMLInputElement);
    expect((field as HTMLInputElement).type).toBe("text");
    expect(field).toBeEnabled();
    expect(field).not.toHaveAttribute("readonly");
    expect(field).not.toHaveAttribute("aria-readonly");
  });

  it("gives a bare address an https scheme and asks the window to open it", async () => {
    const requests: Record<string, unknown>[] = [];
    installChannel(
      (command) =>
        command === "browser.open"
          ? { ok: true, open: true, url: "https://example.com/" }
          : closed,
      (request) => requests.push(request),
    );
    render(<Browser />);

    fireEvent.change(screen.getByLabelText("Address"), { target: { value: "example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Open" }));

    await waitFor(() =>
      expect(screen.getByText("The browser window is open at https://example.com/.")).toBeInTheDocument(),
    );
    // The page hands the window the address it normalised -- scheme added, no
    // further rewriting -- and the window parses it.
    expect(requests.find((request) => request.cmd === "browser.open")).toMatchObject({
      url: "https://example.com",
    });
  });

  it("refuses anything that is not http(s) before the window hears of it", async () => {
    const commands = installChannel(() => closed);
    render(<Browser />);

    fireEvent.change(screen.getByLabelText("Address"), {
      target: { value: "javascript:alert(1)" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open" }));

    expect(
      await screen.findByText("The in-app browser opens http and https addresses only."),
    ).toBeInTheDocument();
    expect(commands).not.toContain("browser.open");
  });

  it("sends back, forward, reload and close to the window once it is open", async () => {
    const commands = installChannel((command) =>
      command === "browser.close" ? closed : { ok: true, open: true, url: "https://example.com/" },
    );
    render(<Browser />);
    fireEvent.change(screen.getByLabelText("Address"), { target: { value: "https://example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Back" })).toBeEnabled());

    // Each control locks while its call is in flight, so the presses are
    // awaited one at a time -- which is also how a reader presses them.
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await waitFor(() => expect(commands).toContain("browser.back"));
    fireEvent.click(screen.getByRole("button", { name: "Forward" }));
    await waitFor(() => expect(commands).toContain("browser.forward"));
    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    await waitFor(() => expect(commands).toContain("browser.reload"));

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() =>
      expect(screen.getByText("The browser window is closed.")).toBeInTheDocument(),
    );
    expect(commands).toEqual(
      expect.arrayContaining(["browser.back", "browser.forward", "browser.reload", "browser.close"]),
    );
  });
});
