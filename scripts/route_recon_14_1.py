#!/usr/bin/env python3
"""Extract the shipped 14.1 method registry from the bundle and diff vs the pinned table.

Evidence: hatch/index.html (sha256 ab629d8d…). The bundle embeds the client's full
method tables ({method,httpMethod,path,service,noiseOnly,aliases,responseType,
maxResponseBytes,channel,requestBody,requestTimeoutMs}). We extract every entry to
scratch (not committed: Meta-derived protocol data is not vendored per distribution
rules) and print a diff summary for the committed doc.
"""
import json, re, sys

BUNDLE = "/workspace/hermes/cache/scratch/rea-muse/extracted/Muse Installer/Muse.app/Contents/Resources/hatch/index.html"
SCRATCH = "/workspace/hermes/cache/scratch/rea-muse/methods-14.1.json"
OUT = "docs/endo-14.1-routes.md"
today = "Nov 30, 2026"

import muse as pinned
pin = pinned.ROUTES

text = open(BUNDLE, encoding="utf-8", errors="replace").read()

# Entry shape: {method:`name`,httpMethod:`VERB`,path:`...`,...}; backtick-quoted
# values (including path templates like `{capabilities}`) are consumed whole so
# their braces cannot terminate the entry.
entry_re = re.compile(r"\{method:`[^`]+`(?:[^`{}]|`[^`]*`)*\}", re.S)

entries = []
for m in entry_re.finditer(text):
    chunk = m.group(0)
    def f(field):
        mm = re.search(field + r":`([^`]*)`", chunk)
        return mm.group(1) if mm else None
    def g(field):
        mm = re.search(field + r":(\S+)[,}]", chunk)
        return mm.group(1) if mm else None
    name = f("method")
    http = f("httpMethod")
    path = f("path")
    # Registry entries always carry httpMethod and a path literal; objects that
    # only reused the `method:` key (fetch helpers, verb words) are not routes.
    if not name or not http or not path or not path.startswith("/"):
        continue
    entries.append({
        "method": name,
        "http": http,
        "path": path,
        "service": f("service"),
        "noiseOnly": g("noiseOnly") == "!0",
        "aliases": f("aliases"),
        "responseType": f("responseType"),
        "maxResponseBytes": g("maxResponseBytes"),
        "channel": f("channel"),
        "requestBody": f("requestBody"),
        "requestTimeoutMs": g("requestTimeoutMs"),
    })

json.dump(entries, open(SCRATCH, "w"), indent=0)
print(f"extracted {len(entries)} methods to scratch")

names = {e["method"] for e in entries}
pin_names = set(pin)
new = sorted(n for n in names if n not in pin_names)
gone = sorted(n for n in pin_names if n not in names)
path_of = {e["method"]: e["path"] for e in entries}
pin_path = {n: (s.get("path") if isinstance(s, dict) else s) for n, s in pin.items()}
paths = sorted(n for n in names & pin_names if path_of.get(n) != pin_path.get(n))
entry_of = {e["method"]: e for e in entries}

out = [
    "# Endo 14.1 route re-mine (M1)",
    "",
    f"Recon: {today}. Source: `hatch/index.html` from `Muse-14.1.dmg` "
    "(sha256 `ab629d8d2ab…`). The shipped client embeds its method registry "
    "(`{{method,httpMethod,path,service,noiseOnly,…}}` arrays); every entry "
    "was extracted with a brace-aware parser (backtick-quoted values, including "
    "path templates, are consumed whole). Full extracted table stays in scratch "
    "(`methods-14.1.json`, not committed: protocol tables are not vendored per "
    "distribution rules).",
    f"Pinned table: `muse-mcp` pin `965cc2f19` with {len(pin_names)} routes.",
    "",
    f"**14.1 registry: {len(names)} methods. New vs pin: {len(new)}. In pin but "
    f"no 14.1 entry: {len(gone)} (rename candidates, never removals). Same name, "
    f"different path: {len(paths)}.**",
    "",
]
if gone:
    out += ["## Pinned routes with no 14.1 registry entry (rename candidates)", "",
            "| route | path (pin) |", "|---|---|"]
    for n in gone:
        out.append(f"| {n} | `{pin_path.get(n)}` |")
    out.append("")
if paths:
    out += ["## Same name, different path", "", "| route | pin | 14.1 |", "|---|---|---|"]
    for n in paths:
        out.append(f"| {n} | `{pin_path.get(n)}` | `{path_of.get(n)}` |")
    out.append("")
out += ["## New in 14.1 (absent from the pin)", "", "| method | http | path | service | noiseOnly |", "|---|---|---|---|---|"]
for n in new:
    e = entry_of[n]
    out.append(f"| {n} | {e['http']} | `{e['path']}` | {(e['service'] or '')} | {e['noiseOnly']} |")
out += ["", "## Namespace presence (pinned routes with a 14.1 entry)", "", "| namespace | pinned | 14.1 |", "|---|---|---|"]
by_ns = {}
for n in names & pin_names:
    ns = n.split(".")[0]
    by_ns.setdefault(ns, [0, 0])
    by_ns[ns][1] += 1
for n in pin_names:
    ns = n.split(".")[0]
    by_ns.setdefault(ns, [0, 0])
    by_ns[ns][0] += 1
for ns, (tot, hits) in sorted(by_ns.items(), key=lambda kv: -kv[1][1]):
    if hits:
        out.append(f"| {ns} | {tot} | {hits} |")
open(OUT, "w", encoding="utf-8").write("\n".join(out) + "\n")
print(f"\nwrote {OUT}: {len(new)} new candidates, {len(gone)} rename candidates, {len(paths)} path diffs")
