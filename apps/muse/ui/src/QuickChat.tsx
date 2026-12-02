import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { call, channelAvailable } from "./api";
import type { ChatSnapshot } from "./types";

// How often the open surface re-asks for the transcript. The app owns the
// reads -- its own polling and its streaming rewrite -- so this window follows
// the rows the native list last built and costs no wire trip of its own.
const POLL_MS = 2000;

/// The reply line, worded exactly as the native surface words it: the newest
/// assistant turn of the transcript the chat page also follows, the app's own
/// "replying" state while a stream is open, and nothing else. A page that has
/// read nothing says so instead of claiming an empty answer.
export function quickReply(snapshot: ChatSnapshot | null): string {
  const rows = snapshot?.rows ?? [];
  for (let index = rows.length - 1; index >= 0; index -= 1) {
    const row = rows[index];
    if (row.role === "assistant" && row.text.trim() !== "") return row.text.trim();
  }
  if (snapshot?.sending) return "Muse is replying…";
  return "No reply yet.";
}

/// The compact compose surface: one entry, one Send, the reply as the app
/// streams it, and a Close that only hides it.
///
/// It sends through the app's own `chat.send`, the command the chat page's
/// composer uses, so the stream, the send slot and the transcript are the ones
/// the native window already runs. Quick Chat is a second way in, never a
/// second connection.
export function QuickChat() {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [snapshot, setSnapshot] = useState<ChatSnapshot | null>(null);
  const input = useRef<HTMLInputElement | null>(null);
  const sentence = (failure: unknown) =>
    failure instanceof Error ? failure.message : String(failure);

  const refresh = useCallback(async () => {
    if (!channelAvailable()) {
      setNote("The app's command channel is not available in this window.");
      return;
    }
    try {
      setSnapshot(await call<ChatSnapshot>("chat.snapshot"));
    } catch (failure) {
      setNote(sentence(failure));
    }
  }, []);

  // While it is open the surface follows the transcript, so a reply that
  // streams in grows here the same way it grows in the native window.
  useEffect(() => {
    if (!open) return;
    void refresh();
    const timer = setInterval(() => {
      void refresh();
    }, POLL_MS);
    input.current?.focus();
    return () => clearInterval(timer);
  }, [open, refresh]);

  const close = useCallback(() => {
    setOpen(false);
    setNote(null);
  }, []);

  // Reachable from any page: Ctrl+Shift+Space opens or closes it wherever the
  // reader is, and Escape closes it without touching the page underneath.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && open) {
        close();
        return;
      }
      if (event.ctrlKey && event.shiftKey && event.code === "Space") {
        event.preventDefault();
        setOpen((was) => !was);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, close]);

  const send = async (event?: FormEvent) => {
    event?.preventDefault();
    const text = draft.trim();
    if (pending) return;
    // A blank press is answered in place and sends nothing.
    if (text.length === 0) {
      setNote("Type a message first.");
      return;
    }
    if (!channelAvailable()) {
      setNote("The app's command channel is not available in this window.");
      return;
    }
    setPending(true);
    setNote(null);
    try {
      await call<{ ok: boolean }>("chat.send", 30_000, { text });
      // The app took it: the entry clears, and the transcript it streams back
      // is what this surface paints.
      setDraft("");
      await refresh();
    } catch (failure) {
      // The app's own sentence, and the draft stays: nothing typed is lost to
      // a refusal, and a refusal is never an empty box.
      setNote(sentence(failure));
    } finally {
      setPending(false);
    }
  };

  return (
    <div className="quick-chat-root">
      <button
        type="button"
        className="quick-chat-open"
        aria-label="Quick chat"
        aria-expanded={open}
        title="Quick chat (Ctrl+Shift+Space)"
        onClick={() => setOpen((was) => !was)}
      >
        ✦ Quick chat
      </button>
      {open && (
        <section className="quick-chat-panel" aria-label="Quick chat">
          <div className="quick-chat-head">
            <span className="quick-chat-title">Quick chat</span>
            <button
              type="button"
              className="quick-chat-close"
              aria-label="Close quick chat"
              onClick={close}
            >
              Close
            </button>
          </div>
          <form className="quick-chat-form" onSubmit={(event) => void send(event)}>
            <input
              ref={input}
              className="quick-chat-input"
              aria-label="Quick message"
              placeholder="Message Muse"
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
            />
            <button type="submit" className="quick-chat-send" disabled={pending}>
              {pending ? "Sending…" : "Send"}
            </button>
          </form>
          {note && (
            <p className="note quick-chat-note" role="status">
              {note}
            </p>
          )}
          <p className="quick-chat-reply" aria-live="polite">
            {quickReply(snapshot)}
          </p>
        </section>
      )}
    </div>
  );
}
