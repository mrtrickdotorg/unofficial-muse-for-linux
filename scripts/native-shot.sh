#!/bin/sh
# Look at the native chat without a desktop.
#
# Starts a virtual X display if there is not one, launches the app on the
# scripted turn (`MUSE_FIXTURE=turn`, debug builds only -- see
# apps/muse/src/fixture.rs), and saves four PNGs of the chat surface: opening,
# reply arriving with the running-status row up, the long quiet stretch where
# that row must hold still, and the finish where it must be gone.
#
# The window is the native GTK one (`MUSE_SHELL=gtk`): the running-status row
# lives in that widget tree, and the shell window needs WebKit and its own
# binary. The fixture is a debug-build seam, so a release binary is refused
# rather than quietly captured.
#
# A machine with the distro's xvfb package needs nothing but this file. Where
# the server comes from a toolbox bundle, the optional helper beside it
# (xvfb-toolbox.sh) is called only after a plain start fails.
#
# Usage: scripts/native-shot.sh [outdir]     (default: artifacts/native-shots)
#   MUSE_DISPLAY              display to use (default :7); started if absent
#   MUSE_FIXTURE_DELTA_MS     delta spacing (default 700, passed to the app)
#   MUSE_FIXTURE_GAP_MS       quiet stretch (default 12000, passed to the app)
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
OUT=${1:-"$ROOT/artifacts/native-shots"}
DISPLAY=${MUSE_DISPLAY:-:7}
export DISPLAY
DELTA=${MUSE_FIXTURE_DELTA_MS:-700}
GAP=${MUSE_FIXTURE_GAP_MS:-12000}
APP="$ROOT/target/debug/muse"
TOOLBOX_XVFB="$ROOT/scripts/xvfb-toolbox.sh"

fail() {
    echo "native-shot: $*" >&2
    exit 1
}

# A lean machine can keep the X tools outside PATH; the toolbox bundle is where
# this checkout keeps them (scripts/muse-gui.sh reads the same bundle).
X11_BIN=${MUSE_X11_BIN:-"$HOME/ubuntu-x/usr/bin"}
find_tool() {
    command -v "$1" 2>/dev/null && return 0
    [ -x "$X11_BIN/$1" ] && { echo "$X11_BIN/$1"; return 0; }
    return 1
}

[ -x "$APP" ] || fail "no binary at $APP (cargo build -p muse first)"
XWININFO=$(find_tool xwininfo) || fail "xwininfo is needed to find the window"
XVFB=$(find_tool Xvfb) || true

mkdir -p "$OUT"
LOG="$OUT/app.log"
: >"$LOG"

display_answers() {
    "$XWININFO" -display "$DISPLAY" -root >/dev/null 2>&1
}

# The bundled X server carries its own libraries. They go last: its fontconfig
# in front of the GTK bundle's pango is a symbol lookup error, not a display.
case "${XVFB:-}" in
    "$HOME"/*)
        case ":${LD_LIBRARY_PATH:-}:" in
            *":$HOME/ubuntu-x/usr/lib/x86_64-linux-gnu:"*) ;;
            *) export LD_LIBRARY_PATH="$HOME/muse-gtk/lib:$HOME/ubuntu-x/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" ;;
        esac
        ;;
esac

xvfb_pid=""
started_display=0
wait_for_display() {
    tries=0
    while [ "$tries" -lt 40 ]; do
        display_answers && return 0
        kill -0 "$xvfb_pid" 2>/dev/null || return 1
        sleep 0.25
        tries=$((tries + 1))
    done
    return 1
}

start_display() {
    "$@" >>"$LOG" 2>&1 &
    xvfb_pid=$!
    wait_for_display
}

if ! display_answers; then
    [ -n "$XVFB" ] || fail "nothing answers on $DISPLAY and there is no Xvfb to start one"
    started_display=1
    if ! start_display "$XVFB" "$DISPLAY" -screen 0 1600x1000x24 -nolisten tcp -noreset; then
        kill -TERM -"$xvfb_pid" 2>/dev/null || kill "$xvfb_pid" 2>/dev/null || true
        [ -x "$TOOLBOX_XVFB" ] ||
            fail "Xvfb did not come up on $DISPLAY, and $TOOLBOX_XVFB is not there to try the bundle (log: $LOG)"
        # The helper execs through unshare, so it runs in its own session and the
        # server is never the recorded PID: its own session is what makes the
        # teardown below stop the display.
        if command -v setsid >/dev/null 2>&1; then
            start_display setsid "$TOOLBOX_XVFB" "$DISPLAY" || fail "Xvfb did not come up on $DISPLAY (log: $LOG)"
        else
            start_display "$TOOLBOX_XVFB" "$DISPLAY" || fail "Xvfb did not come up on $DISPLAY (log: $LOG)"
        fi
    fi
fi

# The fixture keeps the reader's own profile out of the picture: a throwaway
# config root, and the first-run marker pre-made so no dialog stands over the
# page being captured.
PROFILE=$(mktemp -d "${TMPDIR:-/tmp}/muse-native-shot.XXXXXX")
mkdir -p "$PROFILE/config/unofficial-muse-for-linux"
: >"$PROFILE/config/unofficial-muse-for-linux/first-run-done"

app_pid=""
cleanup() {
    if [ -n "$app_pid" ]; then
        kill "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
    if [ -n "$xvfb_pid" ]; then
        kill -TERM -"$xvfb_pid" 2>/dev/null || kill "$xvfb_pid" 2>/dev/null || true
    fi
    rm -rf "$PROFILE"
}
trap cleanup EXIT INT TERM

window_id() {
    "$XWININFO" -display "$DISPLAY" -root -tree 2>/dev/null |
        awk '/"Unofficial Muse for Linux"/ {print $1; exit}'
}

env MUSE_SHELL=gtk MUSE_FIXTURE=turn \
    MUSE_FIXTURE_DELTA_MS="$DELTA" MUSE_FIXTURE_GAP_MS="$GAP" \
    DISPLAY="$DISPLAY" GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1 \
    HOME="$PROFILE" XDG_CONFIG_HOME="$PROFILE/config" XDG_DATA_HOME="$PROFILE/data" \
    TMPDIR="$PROFILE" \
    "$APP" >>"$LOG" 2>&1 &
app_pid=$!

tries=0
WINDOW=""
while [ "$tries" -lt 80 ]; do
    WINDOW=$(window_id)
    [ -n "$WINDOW" ] && break
    kill -0 "$app_pid" 2>/dev/null || fail "the app exited before mapping a window (log: $LOG)"
    sleep 0.25
    tries=$((tries + 1))
done
[ -n "$WINDOW" ] || fail "no app window appeared on $DISPLAY (log: $LOG)"

nap_ms() {
    python3 -c 'import sys, time; time.sleep(max(0, int(sys.argv[1])) / 1000.0)' "$1"
}

# A frame taken before the window's first paint is a black rectangle: that is
# a capture failure, not a finding, so wait for the frame to have content.
shot() {
    name=$1
    tries=0
    while [ "$tries" -lt 8 ]; do
        python3 "$ROOT/scripts/x11-shot.py" "$WINDOW" "$OUT/$name.png" >/dev/null
        if [ "$(wc -c <"$OUT/$name.png")" -gt 5000 ]; then
            echo "captured $name"
            return 0
        fi
        sleep 0.3
        tries=$((tries + 1))
    done
    fail "the window never painted ($name.png stayed blank)"
}

# The turn started when the chat page was built, so the clock runs from the
# first mapped frame. These four bracket it: the opening, the reply arriving
# mid-deltas, the quiet stretch, and the finish.
nap_ms 500
shot 1-opening
nap_ms $((DELTA * 2))
shot 2-reply-arriving
nap_ms $((DELTA * 2 + GAP / 2))
shot 3-quiet-stretch
nap_ms $((GAP / 2 + 1200))
shot 4-finished

# The two things these frames are for: the reply arrived, and the
# running-status row did not outlive the turn.
if cmp -s "$OUT/1-opening.png" "$OUT/2-reply-arriving.png"; then
    fail "the reply never reached the transcript: the opening and arriving frames are identical"
fi
if cmp -s "$OUT/3-quiet-stretch.png" "$OUT/4-finished.png"; then
    fail "the running-status row outlived the turn: the quiet-stretch and finished frames are identical"
fi
if ! grep -q "muse fixture: turn scripted" "$LOG"; then
    fail "the app never logged a scripted turn: is $APP a debug build with the fixture? (log: $LOG)"
fi

echo "native-shot: window $WINDOW on $DISPLAY, app log $LOG"
ls -1 "$OUT"/[1-4]-*.png
[ "$started_display" -eq 1 ] && echo "native-shot: display $DISPLAY was virtual and is stopped"
exit 0
