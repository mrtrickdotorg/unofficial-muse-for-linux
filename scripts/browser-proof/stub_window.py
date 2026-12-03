#!/usr/bin/python3
"""The stub app behind the window: answers its command channel.

The window binary does not own the shell page's data: what the app knows arrives
as one JSON request per line on the window's stdin, and each answer goes back on
its stdout. For the in-app browser proof none of that data matters -- the page
under test is the window's own webview -- so this answers the few commands the
shell page sends with a small fixture: the rail's four pages and one history
row, and the drawer's one chat. Anything else is `ok: true`.

`serve` runs on the window's stdout until the window exits; the driver starts
it on a daemon thread. The fixture is also what the window needs to boot, so
the driver passes `SHELL` in its first `boot` line.
"""
import json

PAGES = [
    {"name": "chat", "title": "Chat"},
    {"name": "browser", "title": "Browser"},
    {"name": "computer", "title": "Computer"},
    {"name": "settings", "title": "Settings"},
]
SHELL = {
    "ok": True,
    "page": "shell",
    "pages": PAGES,
    "account": "Lotus",
    "build": "dev build",
    "history": [{"id": "s-1", "text": "Test thread", "current": True, "primary": False}],
}
CHAT = {
    "thread": "s-1",
    "title": "Test thread",
    "account": "Lotus",
    "status": None,
    "sending": False,
    "staged": [],
    "unread": 0,
    "approvals": {"cards": [], "loaded": True, "note": None},
    "rows": [],
    "loaded": True,
    "error": None,
}


def answer(cmd):
    """The answer to one command; an unknown command was still accepted."""
    if cmd == "shell.snapshot":
        return SHELL
    if cmd == "history.snapshot":
        return {"ok": True, "rows": SHELL["history"]}
    if cmd == "chat.snapshot":
        return {"ok": True, **CHAT}
    if cmd == "search.snapshot":
        return {"ok": True, "query": "", "rows": [], "total": 0, "loaded": False}
    return {"ok": True}


def serve(window):
    """Answer every request until the window closes its side of the pipe."""
    for line in window.stdout:
        line = line.strip()
        if not line:
            continue
        try:
            request = json.loads(line)
        except ValueError:
            continue
        reply = {"id": request.get("id", 0), "reply": answer(request.get("cmd", ""))}
        try:
            window.stdin.write(json.dumps(reply) + "\n")
            window.stdin.flush()
        except (BrokenPipeError, ValueError):
            return
