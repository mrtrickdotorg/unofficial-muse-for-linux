#!/usr/bin/env python3
"""Compare an installed community adapter with the commit this tree pins.

    python3 scripts/adapter-pin-check.py                 # this seat's install
    python3 scripts/adapter-pin-check.py --installed DIR # an explicit install

Why: the app fails a route the pin does not know exactly like a service
refusal ("the gateway request failed"), so an install that lags the tree reads
as a broken service. This prints the pinned commit, the installed commit, the
route count, and whether the installer's integrity manifest is present; it
exits 1 on any mismatch so CI can gate it.
"""
import argparse
import json
import pathlib
import re
import subprocess
import sys

TREE = pathlib.Path(__file__).resolve().parents[1]
SETUP = TREE / "scripts" / "setup-account-bridge.sh"
DEFAULT = pathlib.Path.home() / ".local/share/unofficial-muse-for-linux/account-bridge"


def pinned_commit():
    text = SETUP.read_text(encoding="utf-8")
    match = re.search(r'SOURCE_COMMIT\s*=\s*"([0-9a-f]{40})"', text)
    if not match:
        raise SystemExit(f"no SOURCE_COMMIT found in {SETUP}")
    return match.group(1)


def installed_commit(install):
    source = install / "source"
    if not (source / ".git").exists():
        return None
    result = subprocess.run(["git", "-C", str(source), "rev-parse", "HEAD"],
                            capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installed", default=str(DEFAULT))
    args = parser.parse_args(argv)

    install = pathlib.Path(args.installed)
    want = pinned_commit()
    have = installed_commit(install)
    routes = install / "source" / "routes.json"
    manifest = install / "source" / ".manifest-sha256"

    methods = "missing"
    if routes.is_file():
        try:
            table = json.loads(routes.read_text(encoding="utf-8"))
            rows = table if isinstance(table, list) else table.get("routes", [])
            methods = str(len(rows))
        except (OSError, ValueError):
            methods = "unreadable"

    print(f"pin        {want}")
    print(f"installed  {have or 'no git checkout at ' + str(install / 'source')}")
    print(f"routes     {methods}")
    print(f"manifest   {'present' if manifest.is_file() else 'missing'}")

    if have != want:
        print("MISMATCH: the installed adapter is not the pinned commit; "
              "run scripts/setup-account-bridge.sh --prefix with a new path "
              "(moving an existing install aside first).")
        return 1
    if not manifest.is_file():
        print("MISMATCH: the install has no integrity manifest; the bridge will "
              "refuse it at run time.")
        return 1
    print("ok: the installed adapter is the pinned commit")
    return 0


if __name__ == "__main__":
    sys.exit(main())
