# Building

## Native development and offline gates

The workspace uses edition 2024 and is verified with Rust 1.99; a lower minimum compiler version has not been established. Development also requires Bash and `/usr/bin/python3`; the workspace itself links no GTK or WebKit (the shell window is its own project, `apps/muse-window`). On Debian/Ubuntu install `build-essential` and `python3`; on Fedora install `gcc` and `python3`.

```sh
# One-time, non-root setup of a pinned external test/runtime dependency.
./scripts/setup-account-bridge.sh
./scripts/test-account.sh
cargo fmt --all -- --check
cargo build --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo run -p muse
```

`test-account.sh` syntax-checks all shell scripts under `scripts/`, compiles Python source without writing bytecode, parses the installer's embedded Python via `--help`, and runs all offline unittest cases under the bridge interpreter it finds by itself -- the installation `setup-account-bridge.sh` writes, or the one `MUSE_ACCOUNT_TEST_PYTHON` names -- after checking that installation's commit against the installer's pin. No variable has to be exported for the default install; a missing, stale or unusable bridge fails the gate with the exact command to run instead of skipping the wire tests. The gate fails if any test is skipped. Its scratch directory comes from `XDG_RUNTIME_DIR` or `HOME` (verified private: owned by the runner, no group/other bits) rather than `/tmp`, because the sign-in tests prove their config directory's whole path is private and a host whose `/tmp` belongs to `nobody`, or a checkout inside a group-writable tree, would otherwise fail those cases for reasons unrelated to the code. Account/login tests use controlled fakes; local-host wire tests use the pinned external runtime's real protobuf classes with fake gateway IO. No account credentials, live service, or actual installed browser are used. Installing the dependency requires network access; running these tests does not.

CI installs the same pinned external runtime for tests and retains formatting, locked workspace build/test, the shell-window update-card check, and warning-denying Clippy checks. Unit tests do not establish live browser sign-in, service compatibility, packaged GUI behavior, or actual device registration.

## Live model-server smoke test

The provider adapter's wire shape is proven offline by a loopback mock. On a
machine running Ollama with any non-embedding chat model pulled, one test also
makes a real turn; it prints the reply, or why it skipped, and is a check to run
by hand rather than a gate:

```sh
cargo test -p muse-meta-api --test ollama_live --locked -- --nocapture
```

It reads Ollama's model list (`/api/tags`) and asks the first chat model already
pulled, and prints `skipped: ...` instead of failing when nothing answers on
`127.0.0.1:11434` or no chat model is pulled, so a machine with no local model
server stays green.
A server that answers but does not serve the app's `llama3.2` is skipped too,
with the `ollama pull` that makes the test run.

## Running the shell window's display check locally

The state layer has no GTK widgets and no ignored widget tests; its behaviour is
covered by the headless workspace tests and the React suite under
`apps/muse/ui`. The display-dependent check CI runs is
`scripts/settings-update-shell.py`: it drives the shell window's update card
through the accessibility tree under Xvfb, covering the busy step, the offered
release, the staged download, the Restart refusal, a broken feed, and a real
staged takeover. Build the window first, then run it:

```sh
cargo build --manifest-path apps/muse-window/Cargo.toml --locked
dbus-run-session -- xvfb-run -a ./scripts/settings-update-shell.py --timeout 150
```

It needs the shell window's GTK 3 / WebKitGTK 4.1 build stack and
`python3-gi`, `gir1.2-atspi-2.0`, `at-spi2-core`, `dbus-x11`, `xvfb` and
`xauth`. On a seat with a display, run
`./scripts/settings-update-shell.py --timeout 150` directly.

Behavioural and visual review happens in the shell window, the surface this port
is checked on: `scripts/muse-gui.sh` opens it on a linked clone, prints its
window id for capture, and takes no flag that selects another window. On this
seat XTEST input does not reach the WebKit view, so presses go through the
accessibility tree, as the update-card check does, or are made by hand. The host
has no capture tool (`spectacle`, `import`, `grim`); visual review still means
looking at the packaged AppImage or adding one of those tools.

## Running the packaged window on a lean seat

A seat without GTK development packages, a container, or root still runs this
checkout's app in the shipped shell window. The app binary links only GLib,
GIO and OpenSSL, so a plain Rust toolchain builds it; the window binary and its
GTK 3 / WebKitGTK 4.1 runtime come from the released AppImage; and the account
bridge is installed under `$HOME` with a hand-bootstrapped venv. This is the
setup these local checks used; no step writes to `/usr`.

The image comes from the `appimage-latest` release; the app's update check
stores it under `~/.cache/muse-updates`. Extraction provides the window binary
and the WebKitGTK 4.1 tree it loads; the bundle's GTK 4 and WebKitGTK 6.0
closure goes unused, because the checkout app links no GTK or WebKit. It also
carries the account sidecars the packaged app ships, which this run does not
use: `MUSE_WINDOW_BIN` names the window, and the app itself is the checkout
build.

```sh
mkdir -p ~/.cache/muse-appimage-extract
cd ~/.cache/muse-appimage-extract
~/.cache/muse-updates/unofficial-muse-for-linux-x86_64.AppImage --appimage-extract
# -> ~/.cache/muse-appimage-extract/squashfs-root/usr/bin/muse-window
```

With Rust on `~/.cargo/bin` (the minimal rustup profile is enough), the app
needs no GTK development package, no prefix script and no library fixups. Its
native dependencies beyond libc are GLib, GIO and OpenSSL, which the seat
provides:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
  | sh -s -- -y --profile minimal --default-toolchain stable
cargo build -p muse --locked
```

The window's WebKitGTK 4.1 library is patched to look for its helper processes
under `/tmp/.webkit2gtk-4.1-umfl`; without that link the window exits with
`Unable to spawn ... WebKitNetworkProcess (No such file or directory)`. The
bundle's WebKitGTK 6.0 tree needs no link: nothing in this run loads it.

```sh
APPDIR="$HOME/.cache/muse-appimage-extract/squashfs-root"
ln -sfn "$APPDIR/usr/lib/webkit2gtk-4.1" /tmp/.webkit2gtk-4.1-umfl
```

The shell window's WebKit media backend wants GStreamer plugins, which the
release bundle does not carry (it ships the libraries, not the plugins). A seat
with none logs `GStreamer element appsink not found. Please install it.` at
launch, and media in a page cannot play. Unpack the base/good plugin set and
PulseAudio's client library under `/tmp`, and name them on the window's
environment:

```sh
cd /tmp && apt-get download gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  libgstreamer1.0-0 libgstreamer-plugins-base1.0-0 libpulse0 pulseaudio-utils
for deb in *.deb; do dpkg -x "$deb" /tmp/muse-media-prefix; done
MEDIA=/tmp/muse-media-prefix
GSTLIB="$MEDIA/usr/lib/x86_64-linux-gnu"
mkdir -p /tmp/muse-local
export PATH="$MEDIA/usr/bin:$PATH"
export GST_PLUGIN_PATH="$GSTLIB/gstreamer-1.0"
export GST_PLUGIN_SCANNER="$GSTLIB/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"
export GST_REGISTRY=/tmp/muse-local/gst-registry.bin
export LD_LIBRARY_PATH="$GSTLIB:$GSTLIB/pulseaudio"
```

None of those paths sits inside the bundle, so `web_shell` keeps them when it
hands the window its environment. The window finds the bundle's own libraries
through its `RUNPATH` (`$ORIGIN/../lib`), and the app drops every bundle path
(and any `webkitgtk-6.0` entry) from the window's `LD_LIBRARY_PATH`, so the two
WebKit generations never meet. The registry file is writable scratch; the
window's plugins are scanned once per launch.

Dictation does not use GStreamer: `voice.rs` records with `parecord`,
`pw-record` or `arecord` (16 kHz mono s16le, 30 s cap) and sends the take
through the bridge's `dictate` op. `parecord` comes from `pulseaudio-utils`
in the same tree (`PATH` above). A recorder killed with SIGKILL leaves the
WAV header's sizes at zero, so the take reads as empty; `stop` sends SIGTERM
first and only force-kills a recorder that ignores it.

The installer refuses a destination under a group-writable ancestor, and its
venv step needs `ensurepip`; where either is missing, install under `$HOME`
and bootstrap the venv by hand, then point it at the pinned `source/`:

```sh
./scripts/setup-account-bridge.sh --prefix "$HOME/muse-account-bridge"
# Refused at ~/.local/share (0775), or "ensurepip is not available".
python3 -m venv --without-pip "$HOME/muse-account-bridge/.venv"
curl -fsSL https://bootstrap.pypa.io/get-pip.py -o /tmp/get-pip.py
"$HOME/muse-account-bridge/.venv/bin/python" /tmp/get-pip.py
"$HOME/muse-account-bridge/.venv/bin/python" -m pip install \
  -r "$HOME/muse-account-bridge/source/requirements.txt"
site=$("$HOME/muse-account-bridge/.venv/bin/python" -I \
  -c 'import sysconfig; print(sysconfig.get_path("purelib"))')
printf '%s\n' "$HOME/muse-account-bridge/source" \
  > "$site/unofficial_muse_account_source.pth"
"$HOME/muse-account-bridge/.venv/bin/python" -I \
  -c 'import muse; from muse_mcp.client import MuseClient; print("ok")'
```

The sign-in sheet defaults its Python field to the bridge only at the standard
path; a `--prefix` install elsewhere falls back to `/usr/bin/python3`, which
imports no `muse_mcp`, so the saved link has to name the venv. Link the manual
installation into the standard path, select its interpreter at sign-in, and keep
it in the saved link (`account/account-connection.json`):

```sh
ln -sfn "$HOME/muse-account-bridge" \
  "$HOME/.local/share/unofficial-muse-for-linux/account-bridge"
```

Launching with `GDK_BACKEND=x11` keeps the window an Xwayland client, which is
what lets `xwininfo` and `scripts/x11-shot.py` see it:

```sh
APPDIR="$HOME/.cache/muse-appimage-extract/squashfs-root"
env GDK_BACKEND=x11 DISPLAY=:0 \
  APPDIR="$APPDIR" GTK_DATA_PREFIX="$APPDIR" GTK_EXE_PREFIX="$APPDIR/usr" \
  XDG_DATA_DIRS="$APPDIR/usr/share:/usr/share" \
  GSETTINGS_SCHEMA_DIR="$APPDIR/usr/share/glib-2.0/schemas" \
  GDK_PIXBUF_MODULE_FILE="$APPDIR/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" \
  MUSE_WINDOW_BIN="$APPDIR/usr/bin/muse-window" \
  ./target/debug/muse
```

```sh
xwininfo -root -tree | grep '"Unofficial Muse for Linux"'
python3 scripts/x11-shot.py 0x1a00003 /tmp/muse-shot.png
DISPLAY=:0 python3 scripts/x11-window.py raise 0x1a00003
```

On this seat XTEST presses do not reach the WebKit view, so sign-in and Sign
out are pressed by hand; the window script only raises or unminimises the window
for a capture. The app's own privacy cases read their whole scratch path, so a
local `cargo test -p muse` over `/tmp` fails six of them: run it with a private
`TMPDIR` (`TMPDIR="$HOME/.cache/muse-tmp"`). The manual venv has no
`installation.json` or `installed-dependencies.txt`, so `test-account.sh` cannot
use it as the default installation; point `MUSE_ACCOUNT_TEST_PYTHON` at the venv
instead. The `GStreamer element appsink not found` line at launch is the
window's media backend asking for the plugin tree above; dictation itself uses
no GStreamer.

## Optional runtime account dependency

The native account path additionally requires an external source checkout and per-user Python 3.10+ environment. Install as a regular user, outside the AppImage/container:

```sh
./scripts/setup-account-bridge.sh
```

Choose the printed absolute `.venv/bin/python` in the app. Setup pins the community source, installs its dependencies, and verifies offline imports/data loading. It does not read or create an authenticated session. Existing destinations are refused, not updated in place. See [account integration](account-integration.md) for exact pin, paths, ownership checks, sign-in/session choice, license/provenance, and protocol drift. Python dependency versions are recorded after resolution, not fully hash-locked; account runtime setup is not a reproducible build of the Rust artifact.

## Pinned x86_64 AppImage build

The container uses Rust 1.99 on Ubuntu 24.04 (the base is that release on purpose: the bundle carries its GTK, and the AppImage's glibc floor is 2.39) with GTK 4 and GTK 3 packaging dependencies, Python and a pinned test-only community runtime for the offline account/host gate. The state layer links no GTK or WebKit and the shell window is GTK 3 + WebKitGTK 4.1; the bundled GTK 4 / WebKitGTK 6.0 closure is unused. The test runtime is installed as an unprivileged build user under `/opt/muse-test` and is **not copied into the AppImage**. The linuxdeploy builder and GTK plugin use pinned version/commit downloads checked by SHA-256 before execution. The base image tag and apt packages are not digest/package-version locked; this is not a bit-for-bit reproducibility claim.

```sh
podman build -f Containerfile.appimage -t muse-linux-appimage-builder .
mkdir -p "$HOME/.cache/muse-linux-cargo"
podman run --rm \
  -e CARGO_HOME=/cargo-cache \
  -v "$PWD:/workspace:Z" \
  -v "$HOME/.cache/muse-linux-cargo:/cargo-cache:Z" \
  -w /workspace \
  muse-linux-appimage-builder \
  ./scripts/build-appimage.sh
```

CI runs this same build on every push to `main` (`.github/workflows/appimage.yml`), and on a manual dispatch run against any ref. A `main` build publishes its result to the rolling [`appimage-latest` release](../../releases/tag/appimage-latest), so the newest artifact is downloadable without a local container build; a dispatched build keeps its result as a workflow artifact only. Each commit gets its own concurrency group, so a burst of pushes can never cancel or replace a build, and every run uploads its AppImage as a workflow artifact named with the commit SHA — every commit pushed to `main` keeps its own downloadable build. The repository keeps one branch, `main`: a change lands there, and that push is what builds and publishes it. Inside the container the tests need `TMPDIR` set to a scratch root with no world-writable ancestors (CI uses `/root/appimage-scratch`), because `/tmp` is rejected by the persistence checks.

The build runs `test-account.sh` and locked workspace Rust tests before creating `dist/unofficial-muse-for-linux-x86_64.AppImage`. `MUSE_BUILD_SKIP_ACCOUNT_TESTS=1` skips only that account gate, for a host without the pinned bridge; the workspace tests still run.

It bundles GTK/runtime support through linuxdeploy and **only our** `muse_account_bridge.py`, `muse_account_login.py`, `muse_account_host.py` and `muse_local_host.py` under `usr/share/unofficial-muse-for-linux/account/`. It also ships the shell window (`apps/muse-window`, built as its own project) as `usr/bin/muse-window` beside `usr/bin/muse`, the icon set at 16/32/48/64/128/256/512 in the hicolor tree, the desktop entry and the AppStream metadata. The window binary is installed *before* linuxdeploy's deploy, so that step deploys its GTK 3 / WebKitGTK 4.1 library closure into the same AppDir, and the WebKitGTK 4.1 helper tree rides in `usr/lib/webkit2gtk-4.1` with the same treatment as the 6.0 set — RUNPATH on the helpers and the injected bundle, the library's compiled-in helper path patched to the staging path the app links on launch — while `patch-webkit-path.py` refuses to package unless both generations were patched. `web_shell::clean_library_path` still strips the bundle's own library entries from the child's `LD_LIBRARY_PATH`, so the two generations never meet in one process. The shell window is the app's only window: if it cannot start, the app reports the failure and exits. It does not bundle the external community checkout, Meta-derived route/descriptors, Python environment, browser, or any credentials. The host must supply the selected Python environment and, for fresh sign-in, a compatible Chromium browser. Host session services, portals, accessibility, display server, and graphics stack are not bundled.

## Building the AppImage on a workstation

Without the container, the same script builds on a host that has both GTK generations' development packages, both WebKit helper trees (WebKitGTK 6.0's is packaged but unused by the state layer), `patchelf`, Python 3 and network access for the pinned linuxdeploy/appimagetool downloads:

```sh
scripts/render-icons.py resources/unofficial-muse-for-linux.svg /tmp/muse-icons 16 32 48 64 128 256 512
MUSE_BUILD_SKIP_ACCOUNT_TESTS=1 ./scripts/build-appimage.sh
# -> dist/unofficial-muse-for-linux-x86_64.AppImage
```

Run it with `pkg-config` able to find the shell window's GTK 3 / WebKitGTK 4.1 development packages; the script bakes absolute library paths and fails loudly when either WebKit helper tree is missing. The icon set under `resources/icons/` and the window's own icons come from `scripts/render-icons.py`, which renders the app SVG through gdk-pixbuf (the app's own image stack) because this tree does not depend on rsvg-convert or ImageMagick: The developer build is a different artifact: `cargo run -p muse` uses `target/debug/muse` and `apps/muse-window/target/debug/muse-window`, and has a checkout, the `target` directories and the window's own dev path behind it. The packaged app finds `muse-window` beside its executable, so no `target` path is involved.

On a host without FUSE the built image still runs (`APPIMAGE_EXTRACT_AND_RUN=1 ./dist/unofficial-muse-for-linux-x86_64.AppImage`).

A rootless host (no container, and no system GTK 4 runtime to deploy) cannot run linuxdeploy's deploy step at all. There, `scripts/repack-appimage.sh` builds the same release binaries and repackages them over a released AppImage's runtime tree (`MUSE_APPIMAGE_BASELINE`, defaulting to `~/.cache/muse-appimage/squashfs-root`), replacing the binaries, sidecars, icons, desktop entry and metadata and packaging with the same appimagetool step. It is a development fallback for looking at the current tree as a bundle; the container build is the published artifact. Both this script and `scripts/build-appimage.sh` stamp the commit into `UMFL_BUILD_SHA` (defaulting to `git rev-parse HEAD` and printed as `Stamped build commit <sha>`) so the packaged update check compares itself against the feed instead of reading up to date from a missing sha, and it now also reads `HTTPS_PROXY`/`ALL_PROXY` the way the rest of the app's traffic does. With that stamp the Settings card names what the feed holds rather than just that something newer exists: the Nov 23, 2026 bundle answered `A newer build is available: a6ed625 (79.4 MB).` against the live feed.

## Release verification boundaries

Inspect the newly built artifact rather than treating source edits or an older AppImage as release evidence. Confirm all three project sidecars are present and no `routes.json`, `desc*.bin`, community source, venv, or saved account credentials are present. Re-run GTK folder-grant and account/history/task/local-host UI checks on that exact artifact. Record dates with timezone and distinguish offline tests, backend checks with an existing session, fresh interactive browser authentication, and actual Linux local-tool dispatch.

Earlier AppImage checks launched on KythOS KDE Wayland through XWayland and exercised the dark UI/navigation and read-only file chooser/list/preview. The GTK packaging hook currently selects X11; that evidence is **not native Wayland support**. It does not verify this batch's new packaged account UI, a fresh login, or Mac-style device pairing. See [the batch verification report](account-verification.md) for the new artifact, real-account backend evidence, and session rejection during the GUI check. Fresh authentication and device pairing still need explicit checks. Account authentication does not turn read-only local files into agent tools; the developer-key adapter remains a separate experiment.
