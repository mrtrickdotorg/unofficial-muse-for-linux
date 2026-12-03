// The JS -> Rust channel: one JSON round trip per command, replied to by the
// native side through window.museReply. Outside the app (a plain browser
// preview) the handlers are absent, and callers fall back to boot data.
import type { Boot, ShellSnapshot } from "./types";

type Reply = { ok?: boolean; error?: string } & Record<string, unknown>;

const pending = new Map<number, (reply: Reply) => void>();
let nextId = 1;

declare global {
  interface Window {
    webkit?: { messageHandlers?: { muse?: { postMessage(body: string): void } } };
    museReply?: (id: number, reply: Reply) => void;
    /// The app's nudge: a native paint just changed what this page shows, so
    /// ask again. Defined by the page, called from WebKit.
    musePolicyReady?: () => void;
    /// The updater's answer landed: the Settings card asks for its snapshot
    /// again instead of waiting on a press that already answered.
    museUpdatesReady?: () => void;
    /// A Tasks read landed: the next run Upcoming names moved, so an open
    /// Upcoming asks for its own snapshot again.
    museUpcomingReady?: () => void;
    /// The portal answered the grant the Computer page asked for: the page
    /// reads the app's state again instead of waiting on a clock.
    museDesktopReady?: () => void;
    /// A chat cache write landed: a switched thread or a growing reply, so
    /// the open chat re-asks its snapshot instead of waiting its poll tick.
    museChatReady?: () => void;
    /// The shell's boot payload was the app's first paint and the app has since
    /// named the account and read its History: the drawer adopts this answer.
    museShellBoot?: (snapshot: ShellSnapshot) => void;
    __MUSE_BOOT__?: Boot;
  }
}

window.museReply = (id, reply) => {
  const settle = pending.get(id);
  if (settle) {
    pending.delete(id);
    settle(reply);
  }
};

export function channelAvailable(): boolean {
  return Boolean(window.webkit?.messageHandlers?.muse);
}

/// One failure as the sentence a page paints: `call` rejects with the app's own
/// words, or with "no channel" when no window is attached -- which the pages
/// say in full rather than echoing the channel's short name.
export function failureText(failure: unknown): string {
  const text = failure instanceof Error ? failure.message : String(failure);
  return text === "no channel"
    ? "The app's command channel is not available in this window."
    : text;
}

export function call<T>(
  cmd: string,
  timeoutMs = 15_000,
  extra?: Record<string, unknown>,
): Promise<T> {
  const handler = window.webkit?.messageHandlers?.muse;
  if (!handler) return Promise.reject(new Error("no channel"));
  // `id` is the reply ticket and `cmd` names the command: a payload field
  // called either would overwrite the envelope, and the page would wait for an
  // answer addressed to a ticket it never had. Refuse it here, by name.
  if (extra && ("id" in extra || "cmd" in extra)) {
    return Promise.reject(
      new Error(`${cmd} may not send id or cmd: they are the channel's own`),
    );
  }
  const id = nextId++;
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error("timed out"));
    }, timeoutMs);
    pending.set(id, (reply) => {
      clearTimeout(timer);
      if (reply && reply.ok === false) {
        reject(new Error(String(reply.error || "refused")));
      } else {
        resolve(reply as T);
      }
    });
    handler.postMessage(JSON.stringify({ id, cmd, ...extra }));
  });
}
