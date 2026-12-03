#!/bin/sh
# The toolbox's Xvfb, on a machine whose own X server cannot start.
#
# Optional. scripts/native-shot.sh starts a plain Xvfb first and only calls
# this after that fails, so a CI image with the xvfb package never runs it. It
# exists for the seats whose Xvfb comes from a bundle rather than the distro.
#
# Why a bundle's Xvfb fails: it invokes `/usr/bin/xkbcomp` with `-R`, the flag
# a current xkbcomp has dropped, so the keymap never compiles and the server
# exits before mapping a window. The bundle also carries no `/usr/bin/xkbcomp`
# and no xkb data under `/usr/share/X11`.
#
# The fix puts the bundle's own xkbcomp where the server looks, inside a
# private mount namespace: no root, and nothing on the machine changes. The
# namespace directories must live on real disk -- an overlay whose upper/work
# directories are on tmpfs will not mount.
#
# It execs the server, so the PID this script is started with is the server's
# and the caller can stop it the usual way. It exits nonzero, saying why, when
# this machine has nothing to work with.
#
# Usage: xvfb-toolbox.sh <display>
#   XVFB          the bundled Xvfb (else $MUSE_X11_BIN/Xvfb, then PATH)
#   MUSE_X11_BIN  where the bundle's X tools live (default ~/ubuntu-x/usr/bin)
set -eu

display=${1:-}
[ -n "$display" ] || {
    echo "xvfb-toolbox: usage: xvfb-toolbox.sh <display>" >&2
    exit 2
}

xvfb=${XVFB:-}
if [ -z "$xvfb" ]; then
    for candidate in "${MUSE_X11_BIN:-$HOME/ubuntu-x/usr/bin}/Xvfb" "$HOME/ubuntu-x/usr/bin/Xvfb"; do
        [ -x "$candidate" ] && { xvfb=$candidate; break; }
    done
fi
if [ -z "$xvfb" ]; then
    xvfb=$(command -v Xvfb || true)
fi
[ -n "$xvfb" ] || {
    echo "xvfb-toolbox: no Xvfb found (set XVFB to a server binary)" >&2
    exit 1
}

prefix=$(CDPATH= cd -- "$(dirname -- "$xvfb")/.." && pwd)
[ -x "$prefix/bin/xkbcomp" ] || {
    echo "xvfb-toolbox: $prefix/bin/xkbcomp is missing; this is not a bundled X server" >&2
    exit 1
}
[ -d "$prefix/share/X11/xkb/symbols" ] || {
    echo "xvfb-toolbox: $prefix/share/X11/xkb has no symbols; nothing to compile a keymap from" >&2
    exit 1
}
command -v unshare >/dev/null 2>&1 || {
    echo "xvfb-toolbox: unshare is missing, so a private mount namespace is not possible here" >&2
    exit 1
}

cache="${XDG_CACHE_HOME:-$HOME/.cache}/muse-native-shot/xkb"
rm -rf "$cache"
mkdir -p "$cache/upper/bin" "$cache/work" "$cache/merged"
cp "$prefix/bin/xkbcomp" "$cache/upper/bin/xkbcomp"
chmod 755 "$cache/upper/bin/xkbcomp"

env NS="$cache" XVFB_BIN="$xvfb" X_DISPLAY="$display" XKB_DIR="$prefix/share/X11/xkb" \
    unshare -Urm --map-root-user bash -c '
        set -eu
        mount -t overlay overlay -o "lowerdir=/usr,upperdir=$NS/upper,workdir=$NS/work" "$NS/merged"
        mount --bind "$NS/merged" /usr
        exec "$XVFB_BIN" "$X_DISPLAY" -screen 0 1600x1000x24 -xkbdir "$XKB_DIR" -nolisten tcp -noreset
    '
