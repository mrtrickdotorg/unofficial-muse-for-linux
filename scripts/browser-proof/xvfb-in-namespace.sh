#!/usr/bin/env bash
# Start Xvfb for the in-app browser proof.
#
# Xorg hard-codes /usr/bin/xkbcomp, so a host whose Xvfb and xkbcomp live in a
# user-level prefix (an extracted package, no root) still needs that path to
# resolve. Where the host has neither /usr/bin/xkbcomp nor root, this runs Xvfb
# in an unprivileged user namespace (`unshare -Urm`, no CAP_* on the host) with
# an overlay over /usr that carries xkbcomp from `X_PREFIX` at that path. The
# host's /usr is not touched: the mount lives only in that namespace.
#
# A host with a system xkbcomp needs none of that, and this runs Xvfb directly.
#
# Usage: scripts/browser-proof/xvfb-in-namespace.sh :99
#
#   X_PREFIX    the user-level prefix (default $HOME/ubuntu-x) with
#               usr/bin/Xvfb, usr/bin/xkbcomp and usr/share/X11/xkb
#   XVFB        the Xvfb to run, when it is neither in the prefix nor on PATH
#   BROWSER_PROOF_NAMESPACE
#               the overlay's working tree (default $X_PREFIX/namespace)
#   BROWSER_PROOF_SCREEN
#               the geometry (default 1400x950x24)
set -euo pipefail

display=${1:-:99}
prefix=${X_PREFIX:-$HOME/ubuntu-x}
screen=${BROWSER_PROOF_SCREEN:-1400x950x24}

xvfb=${XVFB:-}
if [[ -z $xvfb ]]; then
    if [[ -x $prefix/usr/bin/Xvfb ]]; then
        xvfb=$prefix/usr/bin/Xvfb
    else
        xvfb=$(command -v Xvfb || true)
    fi
fi
if [[ -z $xvfb ]]; then
    printf 'error: Xvfb is not in %s/usr/bin or on PATH (install xvfb, or set XVFB)\n' \
        "$prefix" >&2
    exit 2
fi

if [[ -x /usr/bin/xkbcomp ]]; then
    exec "$xvfb" "$display" -screen 0 "$screen" -nolisten tcp -noreset
fi

if [[ ! -x $prefix/usr/bin/xkbcomp ]]; then
    printf 'error: no xkbcomp at /usr/bin/xkbcomp or %s/usr/bin/xkbcomp\n' "$prefix" >&2
    exit 2
fi
if ! unshare -Ur true 2>/dev/null; then
    printf 'error: user namespaces are not available, so xkbcomp cannot be put at /usr/bin\n' >&2
    printf '       install xkbcomp system-wide or move to a host that has it\n' >&2
    exit 2
fi

# The overlay's upper layer carries xkbcomp itself: /usr/bin belongs to the
# lower layer's owner, and a user namespace cannot write into it. Seeding the
# upper layer here, as the caller, needs no such permission.
namespace=${BROWSER_PROOF_NAMESPACE:-$prefix/namespace}
mkdir -p "$namespace/upper" "$namespace/work" "$namespace/merged"
install -D -m 755 "$prefix/usr/bin/xkbcomp" "$namespace/upper/bin/xkbcomp"

export PREFIX=$prefix NAMESPACE=$namespace XVFB_BIN=$xvfb X_DISPLAY=$display \
    X_SCREEN=$screen XKB_DIR=$prefix/usr/share/X11/xkb

exec unshare -Urm --map-root-user bash -c '
set -euo pipefail
# The overlay is namespace-local: /usr is merged with a writable upper layer,
# and only then is xkbcomp copied where Xorg looks for it.
mount -t overlay overlay \
    -o "lowerdir=/usr,upperdir=$NAMESPACE/upper,workdir=$NAMESPACE/work,userxattr" \
    "$NAMESPACE/merged"
mount --bind "$NAMESPACE/merged" /usr
exec "$XVFB_BIN" "$X_DISPLAY" -screen 0 "$X_SCREEN" \
    -xkbdir "$XKB_DIR" -nolisten tcp -noreset
'
