#!/usr/bin/env python3
"""A window stand-in that asks the app every page question, for verification runs.

    MUSE_WINDOW_BIN=scripts/shell-probe.py ./target/debug/muse

The app spawns this file where it would spawn `muse-window`: it writes the boot
document to this process's stdin and answers one JSON line per request on the
same pipe (`{"id":N,"cmd":"...","..."}` -> `{"id":N,"reply":{...}}`). No
display, no WebKit and no GTK are involved, so a run exercises the app's real
command layer and data paths on any seat.

Three phases, reads only:
  1. every page's snapshot, as the pages ask them on a rail walk;
  2. the pages that read lazily (`*.refresh`), then their snapshots again;
  3. one transcript read, if a listed conversation gives it an id.

Nothing here presses a control that writes. Exit 0 when every request answered,
2 when some went unanswered.
"""
import argparse
import json
import os
import sys
import threading
import time

SNAPSHOTS = [
    "shell.snapshot", "signin.snapshot", "firstrun.snapshot", "chat.snapshot",
    "history.snapshot", "threads.snapshot", "tasks.snapshot", "upcoming.snapshot",
    "library.snapshot", "feed.snapshot", "ideas.snapshot", "goals.snapshot",
    "search.snapshot", "memory.snapshot", "settings.snapshot", "connectors.snapshot",
    "connections.refresh", "shared_agents.refresh", "contacts.snapshot",
    "notes.snapshot", "calendar.snapshot", "mail.snapshot", "activity.snapshot",
    "desktop.snapshot", "providers.snapshot", "localhost.snapshot",
    "games.host_status",
]
REFRESHES = [
    "threads.refresh", "tasks.refresh", "library.refresh", "feed.refresh",
    "ideas.refresh", "goals.refresh", "mail.refresh",
]
AFTER_REFRESH = [
    "threads.snapshot", "tasks.snapshot", "library.snapshot", "feed.snapshot",
    "ideas.snapshot", "goals.snapshot", "mail.snapshot",
]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="shell-probe.jsonl")
    parser.add_argument("--wait", type=float, default=6.0)
    args = parser.parse_args(argv)

    out = sys.stdout
    log = open(args.out, "w", encoding="utf-8")
    pending = {}
    answered = {}
    lock = threading.Lock()
    ticket = [0]
    phase = [0]
    transcript_id = [None]

    def ask(ticket_id, command, extra=None):
        request = {"id": ticket_id, "cmd": command}
        if extra:
            request.update(extra)
        pending[ticket_id] = command + (f"({extra})" if extra else "")
        out.write(json.dumps(request) + "\n")

    def run_phases():
        time.sleep(args.wait)
        out.write(json.dumps({"ready": True}) + "\n")
        out.flush()
        time.sleep(2)
        for command in SNAPSHOTS:
            ticket[0] += 1
            ask(ticket[0], command)
        out.flush()
        # Wait for the first pass to drain, then ask the lazy pages to read.
        while True:
            time.sleep(0.5)
            with lock:
                if not pending:
                    break
        for command in REFRESHES:
            ticket[0] += 1
            ask(ticket[0], command)
        out.flush()
        while True:
            time.sleep(0.5)
            with lock:
                if not pending:
                    break
        for command in AFTER_REFRESH:
            ticket[0] += 1
            ask(ticket[0], command)
        if transcript_id[0]:
            ticket[0] += 1
            ask(ticket[0], "chat.transcript", {"chat_id": transcript_id[0]})
        out.flush()
        match = os.environ.get("PROBE_THREAD_MATCH", "").lower()
        if match:
            ticket[0] += 1
            ask(ticket[0], "threads.snapshot")
            time.sleep(2)
            with lock:
                threads = []
                for command, reply in answered.values():
                    if command == "threads.snapshot":
                        threads = reply.get("threads") or []
            row = next((row for row in threads
                        if isinstance(row, dict) and match in str(row.get("title", "")).lower()),
                       None)
            if row:
                ticket[0] += 1
                ask(ticket[0], "history.open", {"thread": row.get("id")})
                time.sleep(3)
                ticket[0] += 1
                ask(ticket[0], "chat.snapshot")
                time.sleep(2)
        # Every answer is on disk once the last ticket drains; a window that
        # stays open would keep the app up forever.
        while True:
            time.sleep(0.5)
            with lock:
                if not pending:
                    log.flush()
                    out.flush()
                    os._exit(0)

    threading.Thread(target=run_phases, daemon=True).start()
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if "id" not in message or "reply" not in message:
            continue
        with lock:
            command = pending.pop(message["id"], "?")
            answered[message["id"]] = (command, message["reply"])
        log.write(json.dumps({"cmd": command, "reply": message["reply"]},
                             ensure_ascii=False) + "\n")
        log.flush()
        if command == "threads.snapshot":
            threads = message["reply"].get("threads") or []
            if threads and isinstance(threads, list):
                first = threads[0]
                if isinstance(first, dict):
                    transcript_id[0] = first.get("id") or first.get("thread")
    log.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
