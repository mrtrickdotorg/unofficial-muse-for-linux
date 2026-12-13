#!/usr/bin/env python3
"""Drive one real turn through the app: new chat, send, stream, stop.

A window stand-in like scripts/shell-probe.py, but interactive: it opens a new
conversation, sends one short prompt, polls the chat snapshot while the reply
streams, then starts a second turn and stops it. It writes a message into the
signed-in account -- use a throwaway seat or accept that the conversation
exists afterwards.

    MUSE_WINDOW_BIN=scripts/chat-probe.py ./target/debug/muse

Exit 0 when the first turn produced a reply and the stop answered; 2 otherwise.
"""
import json
import os
import sys
import threading
import time

PROMPT = "Hermes probe: reply with the single word PONG and nothing else."
SECOND = ("Hermes probe: write two thousand words about the history of tide-pool ecology, "
          "in continuous prose with no headings.")


def main():
    out = sys.stdout
    log = open("chat-probe.jsonl", "w", encoding="utf-8")
    replies = {}
    lock = threading.Lock()
    stop_all = threading.Event()

    def ask(ticket, command, extra=None):
        request = {"id": ticket, "cmd": command}
        if extra:
            request.update(extra)
        out.write(json.dumps(request) + "\n")
        out.flush()

    def record(kind, payload):
        log.write(json.dumps({"kind": kind, "payload": payload}, ensure_ascii=False) + "\n")
        log.flush()

    def drive():
        time.sleep(5)
        out.write(json.dumps({"ready": True}) + "\n")
        out.flush()
        time.sleep(2)
        ask(1, "chat.new")
        time.sleep(2)
        ask(2, "chat.snapshot")
        time.sleep(1)
        ask(3, "chat.send", {"text": PROMPT})
        statuses, lengths = [], []
        ticket = 10
        deadline = time.time() + 120
        reply_seen = False
        while time.time() < deadline and not stop_all.is_set():
            ticket += 1
            ask(ticket, "chat.snapshot")
            time.sleep(0.8)
            snap = replies.get(ticket)
            if not snap:
                continue
            rows = snap.get("rows") or []
            status = snap.get("status")
            if isinstance(status, dict):
                status = status.get("text") or status.get("label") or json.dumps(status)
            text = ""
            for row in rows:
                if isinstance(row, dict) and row.get("role") not in (None, "user"):
                    text = row.get("text") or row.get("body") or text
            if status:
                statuses.append(status[:80])
            lengths.append(len(text))
            if text and "PONG" in text.upper():
                reply_seen = True
                break
        record("turn1", {"reply_seen": reply_seen, "statuses": statuses[-6:],
                         "lengths": lengths[-12:]})
        # Second turn, stopped on purpose: wait for the slot to be idle, send a
        # long prompt, then cancel while it is genuinely running.
        idle_deadline = time.time() + 15
        while time.time() < idle_deadline:
            ticket += 1
            ask(ticket, "chat.snapshot")
            time.sleep(0.6)
            snap = replies.get(ticket) or {}
            if snap and not snap.get("sending"):
                break
        ticket += 1
        ask(ticket, "chat.send", {"text": SECOND})
        time.sleep(1.0)
        ticket += 1
        ask(ticket, "chat.stop")
        stop_answer = None
        wait_until = time.time() + 20
        while time.time() < wait_until:
            if ticket in replies:
                stop_answer = replies[ticket]
                break
            time.sleep(0.5)
        time.sleep(3)
        ticket += 1
        ask(ticket, "chat.snapshot")
        time.sleep(2)
        final = replies.get(ticket, {})
        record("turn2", {"stop": stop_answer, "rows": len(final.get("rows") or []),
                         "status": final.get("status")})
        # Clean up after ourselves: the conversation this probe started is
        # deleted through the app's own two-press path, and only if its title
        # says it is ours.
        ticket += 1
        ask(ticket, "threads.snapshot")
        time.sleep(2)
        threads = (replies.get(ticket) or {}).get("threads") or []
        mine = [row for row in threads
                if isinstance(row, dict) and "hermes probe" in str(row.get("title", "")).lower()]
        deleted = None
        if mine:
            thread_id = mine[0].get("id")
            presses = []
            for attempt in range(4):
                ticket += 1
                ask(ticket, "threads.op", {"thread": thread_id, "verb": "delete"})
                time.sleep(0.6)
                answer = replies.get(ticket) or {}
                presses.append({k: answer.get(k) for k in ("ok", "accepted", "armed", "error")})
                if answer.get("accepted"):
                    break
            ticket += 1
            ask(ticket, "threads.snapshot")
            time.sleep(2)
            after = (replies.get(ticket) or {}).get("threads") or []
            gone = all(row.get("id") != thread_id for row in after if isinstance(row, dict))
            deleted = {"id": thread_id, "gone": gone, "before": len(threads),
                       "after": len(after), "presses": presses}
        record("cleanup", {"found": len(mine), "deleted": deleted})
        print(json.dumps({"turn1_reply": reply_seen, "stop": stop_answer,
                          "rows_after_stop": len(final.get("rows") or [])}))
        log.close()
        os._exit(0 if reply_seen and stop_answer and stop_answer.get("ok") else 2)

    threading.Thread(target=drive, daemon=True).start()
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if "id" in message and "reply" in message:
            with lock:
                replies[message["id"]] = message["reply"]
            record("reply", message)
        else:
            record("push", message)
    stop_all.set()
    return 2


if __name__ == "__main__":
    sys.exit(main())
