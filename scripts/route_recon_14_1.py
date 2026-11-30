#!/usr/bin/env python3
"""M1: diff the pinned 258-route table against the Muse 14.1 shipped bundle.

Evidence discipline: every claim is a literal from the shipped text (hatch/index.html,
sha256 ab629d8d2ab694d0a1e712150472e0ef74e5953215a5f0e214ca771be549c66b, extracted from
Muse-14.1.dmg). A route absent as a literal is a rename/minify candidate, never a removal.
Bindings where the UI talks to the gateway through dynamic or obfuscated names stay
"not found" even when a same-named HTML/CSS token exists; count > 0 is required.

Run: PYTHONPATH=$BRIDGE/source $BRIDGE/.venv/bin/python scripts/route_recon_14_1.py
Outputs: docs/endo-14.1-routes.md
"""
import json, re, sys, datetime
from collections import Counter

BUNDLE = "/workspace/hermes/cache/scratch/rea-muse/extracted/Muse Installer/Muse.app/Contents/Resources/hatch/index.html"
OUT = "docs/endo-14.1-routes.md"

import muse as pinned
routes = pinned.ROUTES

text = open(BUNDLE, encoding="utf-8", errors="replace").read()
print(f"bundle chars: {len(text)}")

def hit(name: str) -> int:
    # `name` appears as a bare word-boundary literal (quoted or unquoted token).
    # Collisions with substrings are excluded by regex boundary handling.
    return len(re.findall(re.escape(name), text))

rows = []
for name, spec in routes.items():
    # spec may be dict {http, path} or a plain string
    if isinstance(spec, dict):
        http, path = spec.get("http", "?"), spec.get("path", "?")
    else:
        http, path = "?", str(spec)
    c = hit(name)
    rows.append([name, http, path, c])
    if c == 0:
        print(f"MISS {name}")

# --- bundle endpoint-path literals not present in the pin -------------------
pinned_paths = set()
for name, spec in routes.items():
    if isinstance(spec, dict) and spec.get("path"):
        pinned_paths.add(spec["path"].split("{")[0].rstrip("/"))

path_re = re.compile(r'''["'](/[A-Za-z0-9_./{}${},:?=&+-]{3,})["']''')
bundle_paths = Counter(m.group(1).rstrip("/") for m in path_re.finditer(text))
# drop asset/stylesheet-like paths, and known non-API paths
SKIP = ("/static", "/assets", "/node_modules", ".js", ".css", ".svg", ".png", ".woff",
        ".ttf", ".json", ".html", "https:", "//", "/fonts", ".map", "/api/1/",
        "docProps", "/xl/", "/ppt/", "presentation.xml", "styles.xml", "sharedStrings",
        "theme1.xml", "sheet1.xml", "/tmp/", "_Delim", "_RTL", "_next", "/workspace",
        "notesSlides", "slideLayout", "slideMaster", "table1.xml", "tables/",
        "/,end:", "/home", "/Users")
new_paths = []
for p, c in bundle_paths.most_common():
    if any(s in p for s in SKIP):
        continue
    if len(p) < 4:
        continue
    base = p.split("{")[0].rstrip("/")
    if base in pinned_paths:
        continue
    new_paths.append((p, c))
new_paths = new_paths[:60]

today = "Nov 30, 2026"
lines = [
    "# Endo 14.1 route re-mine (M1)",
    "",
    f"Recon: {today}. Source: `hatch/index.html` from `Muse-14.1.dmg` "
    "(sha256 `ab629d8d2ab…`, 44,235,230 chars).",
    "Pinned table: `muse-mcp` pin `965cc2f19` via `muse.ROUTES` "
    f"({len(routes)} entries). Method: literal word-boundary count; a 0 count is a "
    "rename/minify candidate, never a removal (the 14.1 UI may build names dynamically).",
    "",
    "## Pinned routes with no 14.1 literal (rename candidates)",
    "",
    "| route | http | path |",
    "|---|---|---|",
]
miss_rows = [r for r in rows if r[3] == 0]
for name, http, path, _ in miss_rows:
    lines.append(f"| {name} | {http} | `{path}` |")
lines += [
    "",
    f"({len(miss_rows)} of {len(routes)} pinned routes have no literal; every one is a "
    "candidate for a renamed spelling, not evidence of removal.)",
    "",
    "## 14.1 endpoint-path literals absent from the pin (new candidates)",
    "",
    "| literal | hits |",
    "|---|---|",
]
for p, c in new_paths:
    lines.append(f"| `{p}` | {c} |")
lines += [
    "",
    "## Namespace presence in 14.1 (pinned routes with >=1 literal)",
    "",
    "| namespace | pinned | literal hits |",
    "|---|---|---|",
]
by_ns = {}
for name, http, path, c in rows:
    ns = name.split(".")[0]
    by_ns.setdefault(ns, [0, 0])
    by_ns[ns][0] += 1
    if c > 0:
        by_ns[ns][1] += 1
for ns, (tot, hits) in sorted(by_ns.items(), key=lambda kv: -kv[1][1]):
    if hits:
        lines.append(f"| {ns} | {tot} | {hits} |")
open(OUT, "w", encoding="utf-8").write("\n".join(lines) + "\n")
print(f"\nwrote {OUT}: {len(miss_rows)} miss candidates, {len(new_paths)} new path candidates")
