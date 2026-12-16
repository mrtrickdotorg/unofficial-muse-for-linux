#!/usr/bin/env python3
"""Make the two AppImage WebKit libraries resolve helpers from usr/lib.

Packaged WebKit builds do not honor WEBKIT_EXEC_PATH (developer mode only).
The bundled window starts in its own usr/lib, which WebKit's bubblewrap
launcher binds read-only via LD_LIBRARY_PATH. No host staging path is used.
Only known NUL-terminated strings in the two engine DSOs are changed; keep
ELF offsets and reject unexpected layouts rather than guessing.
"""
import sys
from pathlib import Path

ENGINES = {
    "webkitgtk-6.0": "libwebkitgtk-6.0.so.4",
    "webkit2gtk-4.1": "libwebkit2gtk-4.1.so.0",
}
SUFFIXES = (b"", b"/injected-bundle/")


def relocated(data, engine):
    package = f"/usr/lib/x86_64-linux-gnu/{engine}".encode()
    legacy = f"/tmp/.{engine}-umfl".encode()
    relative = f"./{engine}".encode()
    for suffix in SUFFIXES:
        new = relative + suffix + b"\0"
        forms = (package + suffix + b"\0", legacy + suffix + b"\0", new)
        if not any(form in data for form in forms):
            raise ValueError(f"missing expected helper path: {package + suffix!r}")
        for old in forms[:2]:
            data = data.replace(old, new.ljust(len(old), b"\0"))
    if package in data or legacy in data:
        raise ValueError(f"unrecognized helper path for {engine}")
    return data


def main(root):
    edits = []
    for engine, soname in ENGINES.items():
        path = (root / soname).resolve(strict=True)
        if path.parent != root or not path.is_file():
            raise ValueError(f"{soname} must resolve inside {root}")
        original = path.read_bytes()
        data = relocated(original, engine)
        if data != original:
            edits.append((path, data))
    for path, data in edits:
        path.write_bytes(data)
        print(f"Relocated helper lookup in {path.name}")


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]).resolve(strict=True))
    except (OSError, ValueError) as error:
        sys.exit(f"Cannot package WebKit helpers: {error}")
