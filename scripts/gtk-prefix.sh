#!/usr/bin/env bash
# Run the app's checks where no GTK development packages are installed and
# no root is available: download Ubuntu noble's GTK 4, Libadwaita and
# WebKitGTK 6.0 development and runtime packages as this user, unpack them
# under /tmp, and run cargo against that tree.
#
# Nothing is installed into /usr and no package-manager lock is touched: apt
# keeps its lists, cache and archives under ${APT_DIR}, dpkg only extracts
# (dpkg -x), and the whole tree is disposable. A completed unpack leaves a
# marker, so later runs skip the download; --refresh re-downloads it.
#
# The host must be Ubuntu noble (the package names and versions are that
# release's) with network access to archive.ubuntu.com. The tree is not a
# packaged app: it proves the tests, not the AppImage or the GUI.
#
# The archive is fetched over HTTPS, and apt verifies its signature the
# normal way against the host's Ubuntu keyring (${GTK_PREFIX_KEYRINGS},
# default /etc/apt/trusted.gpg.d; gpgv and the CA store must be readable
# too). A host where that check cannot work -- no readable keyring, no
# gpgv, no CA store, or a keyring directory pointed elsewhere -- gets a
# warning on stderr and the documented fallback: [trusted=yes] over the
# same HTTPS. The transport stays encrypted, but the archive's signatures
# are not checked; install the keyring, or point GTK_PREFIX_KEYRINGS at it,
# to get verification back.
#
# Usage: scripts/gtk-prefix.sh [--refresh] [-- <command> <args>]
#   scripts/gtk-prefix.sh
#   scripts/gtk-prefix.sh -- cargo clippy -p muse --all-targets --locked -- -D warnings
#   scripts/gtk-prefix.sh -- cargo build -p muse --locked
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
GTK_PREFIX=${GTK_PREFIX:-/tmp/muse-gtk-prefix}
APT_DIR=${APT_DIR:-/tmp/muse-gtk-apt}
KEYRINGS=${GTK_PREFIX_KEYRINGS:-/etc/apt/trusted.gpg.d}
MARKER=$GTK_PREFIX/.unpacked

refresh=0
cargo_args=()
while [ $# -gt 0 ]; do
    case "$1" in
        --refresh) refresh=1 ;;
        --)
            shift
            cargo_args=("$@")
            break
            ;;
        *)
            echo "gtk-prefix: unknown argument: $1" >&2
            exit 2
            ;;
    esac
    shift
done
if [ ${#cargo_args[@]} -eq 0 ]; then
    cargo_args=(cargo test -p muse --locked)
fi

apt_options=(
    -o "Dir::State::lists=$APT_DIR/lists"
    -o "Dir::Cache=$APT_DIR/cache"
    -o "Dir::Cache::archives=$APT_DIR/archives"
    -o "Dir::Etc::sourcelist=$APT_DIR/etc/sources.list"
    -o "Dir::Etc::sourceparts=$APT_DIR/etc/parts"
    -o Debug::NoLocking=true
    -o "APT::Sandbox::User=$(id -un)"
    -o Acquire::Languages=none
    -o APT::Get::List-Cleanup=0
)

if [ "$refresh" -eq 1 ] || [ ! -e "$MARKER" ]; then
    mkdir -p "$APT_DIR/lists" "$APT_DIR/cache" "$APT_DIR/archives" \
        "$APT_DIR/etc/parts" "$GTK_PREFIX"
    total_keyrings=0
    if [ -r /etc/apt/trusted.gpg ] || compgen -G "$KEYRINGS/*.gpg" >/dev/null; then
        total_keyrings=1
    fi
    if [ "$total_keyrings" -eq 1 ] \
        && command -v gpgv >/dev/null 2>&1 \
        && [ -r /etc/ssl/certs/ca-certificates.crt ] \
        && [ -x /usr/lib/apt/methods/https ]; then
        # Point apt at the same keyring the check above read, so the source
        # list and the keyring cannot disagree about where trust lives.
        apt_options+=(-o "Dir::Etc::trustedparts=$KEYRINGS")
        cat >"$APT_DIR/etc/sources.list" <<'EOF'
deb https://archive.ubuntu.com/ubuntu noble main universe
deb https://archive.ubuntu.com/ubuntu noble-updates main universe
EOF
    else
        echo "gtk-prefix: warning: no readable Ubuntu keyring, gpgv, CA store or" >&2
        echo "gtk-prefix: apt HTTPS method: the archive is fetched over HTTPS" >&2
        echo "gtk-prefix: without checking its signatures. Install ubuntu-keyring," >&2
        echo "gtk-prefix: gpgv and ca-certificates, or point GTK_PREFIX_KEYRINGS" >&2
        echo "gtk-prefix: at the host's keyring directory, to verify it." >&2
        cat >"$APT_DIR/etc/sources.list" <<'EOF'
deb [trusted=yes] https://archive.ubuntu.com/ubuntu noble main universe
deb [trusted=yes] https://archive.ubuntu.com/ubuntu noble-updates main universe
EOF
    fi
    apt-get "${apt_options[@]}" update
    # The dev packages bring the pkg-config files and .so links; the runtime
    # packages with their recommendations bring every library the test binary
    # loads, WebKit's included.
    apt-get "${apt_options[@]}" -y --download-only --no-install-recommends \
        install libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev libssl-dev
    apt-get "${apt_options[@]}" -y --download-only \
        install libwebkitgtk-6.0-4 libgtk-4-1 libadwaita-1-0
    # WebKitGTK links liblzo2 but does not depend on the package; it lives in
    # the unmerged /lib tree, so the loader path below carries both.
    apt-get "${apt_options[@]}" -y --download-only install liblzo2-2
    for deb in "$APT_DIR"/archives/*.deb; do
        dpkg -x "$deb" "$GTK_PREFIX"
    done
    : >"$MARKER"
fi

export PATH="$GTK_PREFIX/usr/bin:$PATH"
export PKG_CONFIG_PATH="$GTK_PREFIX/usr/lib/x86_64-linux-gnu/pkgconfig:$GTK_PREFIX/usr/share/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export PKG_CONFIG_SYSROOT_DIR=$GTK_PREFIX
# Ubuntu keeps opensslconf.h in the multiarch include dir, so openssl-sys's
# header probe needs that dir on the compiler's include path.
export CFLAGS="-I$GTK_PREFIX/usr/include/x86_64-linux-gnu${CFLAGS:+ $CFLAGS}"
export LD_LIBRARY_PATH="$GTK_PREFIX/usr/lib/x86_64-linux-gnu:$GTK_PREFIX/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export NO_AT_BRIDGE=1

cd "$ROOT"
exec "${cargo_args[@]}"
