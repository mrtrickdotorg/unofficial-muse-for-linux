#!/usr/bin/env python3
"""AT-SPI read probe (M6): prove the app's accessible names are heard.

Attaches to a running Unofficial Muse window over the AT-SPI bus and prints
the accessible tree's names, roles and widget names — the evidence that the
a11y names the app ships (Chat rail, + new-chat, arrow send, panel toggles,
Feed heart, the Local host buttons, …) are what a screen reader hears.

Run on a seat with the app running and python3-gi + AT-SPI installed:

    python3 scripts/at-spi-probe.py            # whole tree, names only
    python3 scripts/at-spi-probe.py --detail   # role + name + widget name

Exit 0 when the window is found and at least one named node was heard;
exit 1 with an explicit reason (missing gi, missing bus, window not found)
so CI can distinguish "probe could not run" from "names not heard".

The output format is the evidence: one line per node
`<role> <name> [widget=<widget-name>]`, depth-indented.
"""
import argparse
import sys


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--detail", action="store_true",
                        help="also print role and widget name per node")
    parser.add_argument("--name", default="Unofficial Muse",
                        help="window/title substring to attach to")
    args = parser.parse_args(argv)

    try:
        import gi  # noqa: F401
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
    except Exception as error:  # noqa: BLE001 - explicit reason required
        print(f"probe cannot run: python3-gi/Atspi unavailable: {error!r}")
        return 1

    try:
        desktop = Atspi.get_desktop(0)
    except Exception as error:  # noqa: BLE001
        # No AT-SPI bus: the app may be running but accessibility off, or
        # there is no session bus at all.
        print(f"probe cannot run: AT-SPI bus unavailable: {error!r}")
        return 1

    def walk(node, depth, out):
        try:
            name = node.get_name() or ""
            role = node.get_role_name() or ""
        except Exception:  # noqa: BLE001 - a dying node is skipped, not fatal
            return
        if depth == 0 or name or args.detail:
            widget = ""
            try:
                widget = node.get_widget_name() or ""
            except Exception:  # noqa: BLE001
                pass
            line = "  " * depth + (f"<{role}> {name}" if args.detail else name)
            if args.detail and widget:
                line += f" [widget={widget}]"
            if line.strip():
                out.append(line.rstrip())
        try:
            for child in node:
                walk(child, depth + 1, out)
        except Exception:  # noqa: BLE001
            pass

    out = []
    window_found = False
    for i in range(desktop.get_child_count()):
        child = desktop.get_child_at_index(i)
        try:
            title = (child.get_name() or "") + " " + (child.get_role_name() or "")
        except Exception:  # noqa: BLE001
            continue
        if args.name.lower() in title.lower():
            window_found = True
            walk(child, 0, out)

    if not window_found:
        print(f"no accessible window matching {args.name!r}; "
              f"is the app running with accessibility enabled?")
        return 1
    if not out:
        print("window found, but no named nodes were heard")
        return 1
    print("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
