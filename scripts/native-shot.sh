#!/bin/sh
# Look at the native chat without a desktop.
#
# Starts a virtual X display if there is not one, launches the app on the
# scripted turn (`MUSE_FIXTURE=turn`, debug builds only -- see
# apps/muse/src/fixture.rs), and saves PNGs of the chat surface at the four
# moments that matter: the opening state, the reply arriving with the
# running-status row up, the long quiet stretch where that row must hold still,
# and the finish where it must be gone.
#
# The window is the native GTK one (`MUSE_SHELL=gtk`). The shell window needs
# WebKit and its own binary; what this is looking at is the widget tree's
# running-status row, which lives here.
#
# The fixture is a debug-build seam: point this at a release binary and it says
# so instead of capturing a chat that never turns.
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

fail() {
    echo "native-shot: $*" >&2
    exit 1
}

# A lean machine can keep the X tools outside PATH; the toolbox bundle is where
# this checkout keeps them (scripts/muse-gui.sh reads the same bundle).
X11_BIN=${MUSE_X11_BIN:-"$HOME/ubuntu-x/usr/bin"}
find_tool() {
    name=$1
    if command -v "$name" >/dev/null 2>&1; then
        command -v "$name"
        return 0
    fi
    [ -x "$X11_BIN/$name" ] && {
        echo "$X11_BIN/$name"
        return 0
    }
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

# The bundled Xvfb carries its own libraries. They go after the app's own, at
# the end of the path: a fontconfig from the X bundle in front of the GTK
# bundle's pango is a symbol lookup error, not a display.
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

start_xvfb_direct() {
    "$XVFB" "$DISPLAY" -screen 0 1600x1000x24 -nolisten tcp -noreset >>"$LOG" 2>&1 &
    xvfb_pid=$!
    wait_for_display
}

# A bundled Xvfb answers the keyboard the way an old X server did: it runs
# `/usr/bin/xkbcomp` with `-R`, and a current xkbcomp has dropped that flag,
# so the keymap never compiles and the server exits before mapping anything.
# The fix is to put the bundle's own xkbcomp where the server looks, in a
# private mount namespace -- no root, no change to the machine. The namespace
# has to live on a real disk: an overlay whose work dir is on tmpfs will not
# mount.
start_xvfb_namespaced() {
    prefix=$(CDPATH= cd -- "$(dirname -- "$XVFB")/.." && pwd) || return 1
    [ -x "$prefix/bin/xkbcomp" ] || return 1
    [ -d "$prefix/share/X11/xkb/symbols" ] || return 1
    command -v unshare >/dev/null 2>&1 || return 1
    cache="${XDG_CACHE_HOME:-$HOME/.cache}/muse-native-shot/xkb"
    rm -rf "$cache"
    mkdir -p "$cache/upper/bin" "$cache/work" "$cache/merged"
    install -D -m 755 "$prefix/bin/xkbcomp" "$cache/upper/bin/xkbcomp" || return 1
    env NS="$cache" XVFB_BIN="$XVFB" X_DISPLAY="$DISPLAY" XKB_DIR="$prefix/share/X11/xkb" \
        unshare -Urm --map-root-user bash -c '
            set -eu
            mount -t overlay overlay -o "lowerdir=/usr,upperdir=$NS/upper,workdir=$NS/work" "$NS/merged"
            mount --bind "$NS/merged" /usr
            exec "$XVFB_BIN" "$X_DISPLAY" -screen 0 1600x1000x24 -xkbdir "$XKB_DIR" -nolisten tcp -noreset
        ' >>"$LOG" 2>&1 &
    xvfb_pid=$!
    wait_for_display
}

if ! display_answers; then
    [ -n "$XVFB" ] || fail "nothing answers on $DISPLAY and there is no Xvfb to start one"
    started_display=1
    if ! start_xvfb_direct; then
        kill "$xvfb_pid" 2>/dev/null || true
        start_xvfb_namespaced || fail "Xvfb did not come up on $DISPLAY (log: $LOG)"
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
        kill "$xvfb_pid" 2>/dev/null || true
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

# The scripted turn started when the chat page was built, so the clock runs from
# the first mapped frame. The four captures bracket it:
#   the opening          the turn just began
#   the reply arriving   mid-deltas, send still in flight
#   the quiet stretch    the row must be the same row, not a restarted one
#   the finish           the flag is down, the row must be gone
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
if grep -q "muse fixture: no chat page was built" "$LOG"; then
    fail "the fixture ran with no chat page to paint (log: $LOG)"
fi

echo "native-shot: window $WINDOW on $DISPLAY, app log $LOG"
ls -1 "$OUT"/[1-4]-*.png
[ "$started_display" -eq 1 ] && echo "native-shot: display $DISPLAY was virtual and is stopped"
exit 0
