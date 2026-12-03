#!/usr/bin/env bash
# Run the in-app browser proof: a display, the two pages, and the driver.
#
# Start Xvfb when DISPLAY is unset (through xvfb-in-namespace.sh, which knows
# how to put xkbcomp where Xorg looks on a host without root), serve the site on
# a free loopback port, and drive the built window. Screenshots and run.log go
# to `target/browser-proof/`, or `BROWSER_PROOF_OUT`.
#
# Usage: scripts/browser-proof/run.sh
#
#   MUSE_WINDOW          the window binary (default the debug build)
#   BROWSER_PROOF_DISPLAY / DISPLAY
#                        the display to use; unset means one is started
#   BROWSER_PROOF_OUT    where the screenshots and the log go
#   PROOF_ENV            an env file sourced first: a prefix's
#                        LD_LIBRARY_PATH, PATH and display settings
#   X_PREFIX             the user-level GTK/WebKitGTK/X11 prefix (see
#                        xvfb-in-namespace.sh)
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)

fail() {
    printf 'error: %s\n' "$1" >&2
    shift
    for line in "$@"; do
        printf '       %s\n' "$line" >&2
    done
    exit 2
}

if [[ -n ${PROOF_ENV:-} ]]; then
    [[ -f $PROOF_ENV ]] || fail "PROOF_ENV=$PROOF_ENV is not a file"
    # shellcheck disable=SC1090
    . "$PROOF_ENV"
fi

# What an Xvfb seat has to be told that a desktop already supplies: X11 rather
# than a Wayland socket, software GL (Xvfb has no driver), WebKit's renderer
# without DMABuf, and the accessibility bridge the driver reads the window
# through. Set only when unset, so a seat that knows its own values keeps them --
# PROOF_ENV is sourced first for exactly that reason.
export GDK_BACKEND=${GDK_BACKEND:-x11}
export LIBGL_ALWAYS_SOFTWARE=${LIBGL_ALWAYS_SOFTWARE:-1}
export GALLIUM_DRIVER=${GALLIUM_DRIVER:-llvmpipe}
export WEBKIT_DISABLE_DMABUF_RENDERER=${WEBKIT_DISABLE_DMABUF_RENDERER:-1}
export NO_AT_BRIDGE=${NO_AT_BRIDGE:-0}
export GTK_MODULES=${GTK_MODULES:-atk-bridge}

prefix=${X_PREFIX:-$HOME/ubuntu-x}
if ! command -v xwininfo >/dev/null && [[ -d $prefix/usr/bin ]]; then
    PATH=$prefix/usr/bin:$PATH
fi
command -v xwininfo >/dev/null || fail "xwininfo is missing" "install x11-utils"

window=${MUSE_WINDOW:-$root/apps/muse-window/target/debug/muse-window}
[[ -x $window ]] || fail "the window is not built: $window" \
    "cargo build --manifest-path apps/muse-window/Cargo.toml --locked"

out=${BROWSER_PROOF_OUT:-$root/target/browser-proof}
mkdir -p "$out"

display=${BROWSER_PROOF_DISPLAY:-${DISPLAY:-}}
xvfb_pid=
site_pid=
cleanup() {
    [[ -n $site_pid ]] && kill "$site_pid" 2>/dev/null || true
    [[ -n $xvfb_pid ]] && kill "$xvfb_pid" 2>/dev/null || true
}
trap cleanup EXIT

if [[ -z $display ]]; then
    for number in 99 101 103 105; do
        [[ -e /tmp/.X11-unix/X$number ]] && continue
        display=:$number
        break
    done
    [[ -n $display ]] || fail "no free display among :99 :101 :103 :105" \
        "set BROWSER_PROOF_DISPLAY to a display of your own"
    "$here/xvfb-in-namespace.sh" "$display" >"$out/xvfb.log" 2>&1 &
    xvfb_pid=$!
    deadline=$((SECONDS + 20))
    while ((SECONDS < deadline)); do
        xdpyinfo -display "$display" >/dev/null 2>&1 && break
        if ! kill -0 "$xvfb_pid" 2>/dev/null; then
            tail -5 "$out/xvfb.log" >&2 || true
            fail "Xvfb exited before $display came up" "see $out/xvfb.log"
        fi
        sleep 0.3
    done
    xdpyinfo -display "$display" >/dev/null 2>&1 || fail \
        "$display did not come up" "see $out/xvfb.log"
    printf 'display %s ready (see %s/xvfb.log)\n' "$display" "$out"
else
    xdpyinfo -display "$display" >/dev/null 2>&1 || fail \
        "$display is not answering" \
        "unset BROWSER_PROOF_DISPLAY and DISPLAY to let run.sh start one"
fi

port=$(python3 - <<'PY'
import socket

with socket.socket() as probe:
    probe.bind(("127.0.0.1", 0))
    print(probe.getsockname()[1])
PY
)
python3 "$here/site.py" "$port" >"$out/site.log" 2>&1 &
site_pid=$!
if ! python3 - "$port" <<'PY'
import socket
import sys
import time

port = int(sys.argv[1])
deadline = time.monotonic() + 10
while time.monotonic() < deadline:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.5):
            sys.exit(0)
    except OSError:
        time.sleep(0.1)
sys.exit(1)
PY
then
    tail -5 "$out/site.log" >&2 || true
    fail "the site did not answer on port $port" "see $out/site.log"
fi
printf 'serving the two pages on http://127.0.0.1:%s/\n' "$port"

status=0
MUSE_WINDOW="$window" \
BROWSER_PROOF_SITE="http://127.0.0.1:$port/" \
BROWSER_PROOF_OUT="$out" \
DISPLAY="$display" \
    python3 "$here/drive-in-app-browser.py" || status=$?
printf 'screenshots and run.log: %s\n' "$out"
exit "$status"
