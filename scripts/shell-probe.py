#!/usr/bin/env python3
"""A window stand-in that asks the app every page question, for verification runs.

    MUSE_WINDOW_BIN=scripts/shell-probe.py ./target/debug/muse [--out replies.jsonl]

The app spawns this file where it would spawn `muse-window`: it writes the boot
document to this process's stdin and answers one JSON line per request on the
same pipe (`{"id":N,"cmd":"…"}` -> `{"id":N,"reply":{…}}`). No display, no
WebKit and no GTK are involved, so a run exercises the app's real command layer
and data paths on any seat.

Only reads are asked: page snapshots, a refresh, and the transcript/games/status
reads whose arguments are known. Nothing here presses a control that writes.

Exit 0 when every requested command answered; 2 when some went unanswered.
"""
import argparse
import json
import sys
import threading
import time

READS = [
    "shell.snapshot", "signin.snapshot", "firstrun.snapshot", "chat.snapshot",
    "history.snapshot", "threads.snapshot", "tasks.snapshot", "upcoming.snapshot",
    "library.snapshot", "feed.snapshot", "ideas.snapshot", "goals.snapshot",
    "search.snapshot", "memory.snapshot", "settings.snapshot", "connectors.snapshot",
    "connections.refresh", "shared_agents.refresh", "contacts.snapshot",
    "notes.snapshot", "calendar.snapshot", "mail.snapshot", "activity.snapshot",
    "desktop.snapshot", "providers.snapshot", "localhost.snapshot",
    "games.host_status",
]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="shell-probe.jsonl",
                        help="one JSON object per answered command")
    parser.add_argument("--wait", type=float, default=6.0,
                        help="seconds to let the app settle before asking")
    args = parser.parse_args(argv)

    out = sys.stdout
    log = open(args.out, "w", encoding="utf-8")
    pending = {}
    unanswered = []

    def ask():
        time.sleep(args.wait)
        out.write(json.dumps({"ready": True}) + "\n")
        out.flush()
        time.sleep(2)
        for ticket, command in enumerate(READS, 1):
            pending[ticket] = command
            out.write(json.dumps({"id": ticket, "cmd": command}) + "\n")
        out.flush()

    threading.Thread(target=ask, daemon=True).start()
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if "id" in message and "reply" in message:
            command = pending.pop(message["id"], "?")
            log.write(json.dumps({"cmd": command, "reply": message["reply"]},
                                 ensure_ascii=False) + "\n")
            log.flush()
            if not pending:
                break
    else:
        unanswered = [c for c in pending.values()]
    log.close()
    if unanswered:
        print(f"unanswered: {', '.join(unanswered)}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
