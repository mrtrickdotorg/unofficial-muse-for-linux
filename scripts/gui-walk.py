#!/usr/bin/env python3
"""Press every rail page in the running window and print what it painted.

Uses AT-SPI only: it finds the `Pages` landmark, presses each push button in it,
waits for the page, then records the names it can hear (headings, articles,
rows, buttons). Needs python3-gi with Atspi and a live accessibility bus. See
docs/endo-16.0-parity-review.md if the bus is unreachable.
"""
import argparse
import json
import sys
import time


def atspi():
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    return Atspi


def node_children(node):
    try:
        count = node.get_child_count()
    except Exception:
        return []
    out = []
    for index in range(count):
        try:
            out.append(node.get_child_at_index(index))
        except Exception:
            continue
    return out


def walk(node, depth=0):
    yield node, depth
    for child in node_children(node):
        yield from walk(child, depth + 1)


def role(node):
    try:
        return node.get_role_name()
    except Exception:
        return ""


def name(node):
    try:
        return (node.get_name() or "").strip()
    except Exception:
        return ""


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--page", action="append", help="only these pages")
    parser.add_argument("--wait", type=float, default=3.0)
    parser.add_argument("--json", default="")
    args = parser.parse_args(argv)

    Atspi = atspi()
    desktop = Atspi.get_desktop(0)
    pages_landmark = None
    for app in node_children(desktop):
        for node, _ in walk(app):
            if role(node) == "landmark" and name(node) == "Pages":
                pages_landmark = node
                break
        if pages_landmark is not None:
            break
    if pages_landmark is None:
        print("no Pages landmark: is the window up and the a11y bus running?")
        return 1

    buttons = [n for n in node_children(pages_landmark) if role(n) == "push button"]
    if not buttons:
        print("the Pages landmark carries no push buttons")
        return 1
    report = []
    for button in buttons:
        label = name(button)
        if args.page and label not in args.page:
            continue
        action = button.get_action_iface()
        pressed = bool(action and action.do_action(0))
        time.sleep(args.wait)
        heads, articles, rows = [], [], []
        for app in node_children(desktop):
            for node, _ in walk(app):
                role_now = role(node)
                text = name(node)
                if not text:
                    continue
                if role_now == "heading":
                    heads.append(text)
                elif role_now == "article":
                    articles.append(text)
                elif role_now in ("row", "list item", "table row"):
                    rows.append(text)
        entry = {"page": label, "pressed": pressed,
                 "headings": heads[:12], "articles": articles[:8], "rows": rows[:12]}
        report.append(entry)
        print(f"== {label} (pressed={pressed})")
        for line in (heads[:6] + articles[:4] + rows[:6]):
            print("   ", line[:110])
    if args.json:
        with open(args.json, "w", encoding="utf-8") as out:
            json.dump(report, out, indent=2, ensure_ascii=False)
    return 0 if all(item["pressed"] for item in report) else 2


if __name__ == "__main__":
    sys.exit(main())
