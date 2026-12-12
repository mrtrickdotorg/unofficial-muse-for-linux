#!/usr/bin/python3
"""Drive the shell window's update card end to end, without the GTK binary.

The two-window Settings harness drove the native card and its web view at once.
That is gone with the native surface; this check keeps the rounds that only a
window can prove, on the one window the port is checked on:

  * a press on **Check for updates** shows the app working (the button reads
    "Working…" while the feed answer is paced), and the app logs the sentence it
    settled on,
  * an offered release is named with the feed's own build and size, and the card
    then offers **Download update**,
  * the download stages the feed's asset (same bytes, executable, in the cache
    stage dir) and turns the press into **Restart to update**,
  * pressing Restart on a harness copy that may not relaunch is refused: the
    asset is not executed and the app is still up (the marker it would write
    stays absent),
  * a feed that is not a release answers its own failure sentence and offers no
    download,
  * with `MUSE_UPDATE_RESTART=1` the Restart is the real thing: the staged asset
    runs and hands over to a **different build** (a copy of the harness binary
    with its own tag and bytes, not the binary under test), the old app exits,
    the launcher copy beside it is replaced by the staged bytes, and a fresh
    shell window comes back up **from that copy** -- proved by the marker's tag,
    path, pid and digest, `/proc/<pid>/exe`, the new window's process chain and
    the copy's own log. The takeover, not a refusal.

The window is the `muse-window` (Tauri/React) one; `MUSE_SHELL` is cleared before
every launch and nothing here can select another, so the rounds run on the shell
only.

The feed is a file, not the network: `MUSE_UPDATE_FEED` names a release JSON on
disk whose asset is a `file://` path, and `MUSE_UPDATE_DELAY_MS` paces the answer
so the busy step can be read. `APPDIR` is a throwaway directory, because the card
only offers its presses to a copy that thinks it is a bundle.

Usage:
    scripts/settings-update-shell.py
    scripts/settings-update-shell.py --timeout 90 --keep
"""
import argparse
import hashlib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

try:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi  # noqa: E402
except Exception:
    print("settings-update-shell: PyGObject with Atspi is required "
          "(python3-gi, gir1.2-atspi-2.0)", file=sys.stderr)
    sys.exit(2)

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "target" / "debug" / "muse"
TOOLBOX_ENV = Path.home() / ".local" / "share" / "muse-toolbox" / "env.sh"
STAGED_ASSET = "unofficial-muse-for-linux-x86_64.AppImage"
SHA = "0f1e2d3c4b5a69788796a5b4c3d2e1f0a1b2c3d4"
OFFERED = "A newer build is available: 0f1e2d3"
CHECK_LABEL = "Check for updates"
BUSY_LABEL = "Working\u2026"
DOWNLOAD_LABEL = "Download update"
RESTART_LABEL = "Restart to update"


class Failure(Exception):
    pass


def fail(message):
    raise Failure(message)


# ---------------------------------------------------------------- accessibility

def walk(node, out, depth=0, maxdepth=60):
    try:
        out.append((depth, node.get_role_name(), node.get_name() or "", node))
    except Exception:
        return
    if depth >= maxdepth:
        return
    try:
        count = node.get_child_count()
    except Exception:
        return
    for index in range(count):
        try:
            child = node.get_child_at_index(index)
        except Exception:
            continue
        if child is not None:
            walk(child, out, depth + 1, maxdepth)


def nodes(app_name="muse-window"):
    desktop = Atspi.get_desktop(0)
    for index in range(desktop.get_child_count()):
        try:
            app = desktop.get_child_at_index(index)
        except Exception:
            continue
        if app is None or (app.get_name() or "") != app_name:
            continue
        out = []
        walk(app, out)
        return out
    return []


BUTTON_ROLES = {"push button", "button"}


def buttons(name, prefix=False):
    found = []
    for _, role, label, node in nodes():
        # WebKit's accessibility bridge names a plain button "button" on some
        # versions and "push button" on others; both are the same control.
        if role not in BUTTON_ROLES:
            continue
        if (label.startswith(name) if prefix else label == name):
            found.append(node)
    return found


def press(node):
    iface = node.get_action_iface()
    if iface is None:
        fail(f"the button {node.get_name()!r} has no action interface")
    if Atspi.Action.get_n_actions(iface) < 1:
        fail(f"the button {node.get_name()!r} exposes no action")
    if not Atspi.Action.do_action(iface, 0):
        fail(f"pressing {node.get_name()!r} was refused by the page")


def dump(page):
    return "\n".join(
        "  " * depth + f"{role}: {label!r}"
        for depth, role, label, _ in page
    )


def wait_button(name, timeout, present=True):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        found = buttons(name)
        if bool(found) == present and found:
            return found[0]
        if not present and not found:
            return None
        time.sleep(0.2)
    state = "appear" if present else "go away"
    fail(f"the button {name!r} did not {state} within {timeout:.0f}s\n"
         + dump(nodes()))


def wait_log(log_path, needle, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            text = log_path.read_text(errors="replace")
        except OSError:
            text = ""
        if needle in text:
            return text
        time.sleep(0.2)
    try:
        text = log_path.read_text(errors="replace")
    except OSError:
        text = ""
    fail(f"the app never logged {needle!r}\n--- log tail ---\n"
         + "\n".join(text.splitlines()[-25:]))


# ------------------------------------------------------------------- the window

def xwininfo(args, env):
    return subprocess.run(["xwininfo", *args], env=env, capture_output=True,
                          text=True, check=False).stdout


def window_id(env):
    tree = xwininfo(["-root", "-tree"], env)
    for line in tree.splitlines():
        if '("muse-window" "Muse-window")' in line:
            window = line.split()[0]
            if "Map State: IsViewable" in xwininfo(["-id", window], env):
                return window
    return None


def wait_window(env, timeout, not_before=None):
    """A viewable shell window; with `not_before`, one that is not that id."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        window = window_id(env)
        if window is not None and window != not_before:
            return window
        time.sleep(0.3)
    hint = "a new viewable shell window did not appear" if not_before else \
        "no viewable shell window appeared"
    fail(f"{hint} within {timeout:.0f}s")


def stop_running_apps():
    """No app of ours may already be up: each round drives the window it starts.

    `pkill -x` matches the executable name exactly, never a command line, so it
    cannot reach this script or the shell that started it.
    """
    for name in ("muse", "muse-window"):
        subprocess.run(["pkill", "-x", name], capture_output=True, check=False)
    time.sleep(1.0)


# -------------------------------------------------------------------- fixtures

def write_asset(path, marker):
    """The refusal round's asset: writes a marker if it is ever executed."""
    body = (
        "#!/bin/sh\n"
        "# harness asset: the Restart refusal must keep this from running\n"
        f'printf "%s\\n" "$0" >> {shlex.quote(str(marker))}\n'
        "sleep 30\n"
    ).encode() + b"# padding: the download stages a file of some size\n" * 512
    path.write_bytes(body)
    path.chmod(0o755)
    return body


BUILD_LINE = re.compile(r"^muse: build (\S+) tag=(\S*) exe=(.+)$")


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def build_identity(text):
    """The first `muse: build <sha> tag=<tag> exe=<path>` line, as a tuple.

    Every launch states its own build before doing anything else; a staged
    copy's tag is the one its marker carries, so a log can say which copy it
    came from instead of matching whatever build happens to be on disk.
    """
    for line in text.splitlines():
        match = BUILD_LINE.match(line.strip())
        if match:
            return match.groups()
    return None


def stage_build(work, tag):
    """A build that is not the one under test: same binary, its own identity.

    It is a real copy with a tag appended, so its size and digest differ from
    `target/debug/muse` and anything that names the file it ran from can tell
    the two apart.
    """
    build = work / "build" / f"muse-staged-{tag}"
    build.parent.mkdir(parents=True, exist_ok=True)
    body = APP.read_bytes() + f"\n# staged build {tag}\n".encode()
    build.write_bytes(body)
    build.chmod(0o755)
    return build


def write_takeover_asset(path, marker, build, tag, log, library_path, window_bin):
    """The takeover round's asset: record which build it is, then run that build.

    `relaunch_verified` starts the staged file with `LD_LIBRARY_PATH` removed
    (an AppImage child must not inherit the old mount's libraries), so this copy
    puts back the seat's own library path before exec'ing the staged build --
    that is what makes the relaunched shell window real rather than a stub. The
    marker carries the tag, the staged asset's path, the pid the build inherits
    (`exec` keeps it) and the build's digest, so the round can prove the window
    came up from this copy and not from the binary under test.
    """
    lines = [
        "#!/bin/sh\n",
        f"# staged build {tag}: record the handover, then be the app\n",
        f'printf "%s %s %s %s %s\\n" {shlex.quote(tag)} "$0" "$$" '
        f"{shlex.quote(str(build))} {shlex.quote(sha256(build))} "
        f">> {shlex.quote(str(marker))}\n",
    ]
    if library_path:
        lines.append(f"LD_LIBRARY_PATH={shlex.quote(library_path)}\n")
        lines.append("export LD_LIBRARY_PATH\n")
    lines.append(f"MUSE_BUILD_TAG={shlex.quote(tag)}\n")
    lines.append("export MUSE_BUILD_TAG\n")
    lines.append(f"MUSE_WINDOW_BIN={shlex.quote(str(window_bin))}\n")
    lines.append("export MUSE_WINDOW_BIN\n")
    lines.append(f"exec {shlex.quote(str(build))} 2>> {shlex.quote(str(log))}\n")
    body = "".join(lines).encode() + b"# padding: staged assets carry bytes\n" * 512
    path.write_bytes(body)
    path.chmod(0o755)
    return body


def window_binary():
    """The shell window this checkout built; the staged build must find it."""
    direct = ROOT / "apps" / "muse-window" / "target" / "debug" / "muse-window"
    if direct.is_file():
        return direct
    release = ROOT / "apps" / "muse-window" / "target" / "release" / "muse-window"
    if release.is_file():
        return release
    fail(f"the shell window binary is not built: {direct}")


def proc_exe(pid):
    try:
        return os.readlink(f"/proc/{pid}/exe")
    except OSError as error:
        fail(f"process {pid} has no readable executable: {error}")


def proc_parent(pid):
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("PPid:"):
                return int(line.split()[1])
    except (OSError, ValueError):
        return None
    return None


def descends_from(pid, ancestor):
    seen = set()
    while pid and pid not in seen:
        if pid == ancestor:
            return True
        seen.add(pid)
        pid = proc_parent(pid)
    return False


def window_process(env, window):
    """The pid the window's X properties name, or None when it names none."""
    props = subprocess.run(["xprop", "-id", window, "_NET_WM_PID"], env=env,
                           capture_output=True, text=True, check=False).stdout
    if "=" not in props:
        return None
    try:
        return int(props.rsplit("=", 1)[1].strip())
    except ValueError:
        return None


def write_feed(asset, feed_path):
    body = asset.read_bytes()
    feed = {
        "body": f"Rolling x86_64 AppImage built from {SHA} by the AppImage workflow.",
        "assets": [
            {
                "name": STAGED_ASSET,
                "browser_download_url": asset.as_uri(),
                "size": len(body),
                # The app refuses a download the feed did not publish a
                # checksum for, so the harness feed must carry one.
                "digest": f"sha256:{sha256(asset)}",
            }
        ],
    }
    feed_path.write_text(json.dumps(feed))
    return feed_path


def seeded_link(root):
    """A saved link in the throwaway config home: the real one when present.

    CI has no account, so a placeholder link (the app only needs the file to
    exist and name a real interpreter) opens the same window.
    """
    account = root / "config" / "unofficial-muse-for-linux" / "account"
    account.mkdir(parents=True, exist_ok=True)
    (account.parent / "first-run-done").touch()
    source = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    source = source / "unofficial-muse-for-linux" / "account"
    link = {
        "python": "/usr/bin/python3",
        "config_dir": str(account),
        "consent": True,
    }
    real = source / "account-connection.json"
    if real.is_file():
        try:
            link = json.loads(real.read_text())
        except (OSError, ValueError):
            pass
        link["config_dir"] = str(account)
        for name in ("cookies.txt", "config.json"):
            if (source / name).is_file():
                shutil.copy2(source / name, account / name)
    (account / "account-connection.json").write_text(json.dumps(link))
    account.chmod(0o700)
    for child in account.iterdir():
        child.chmod(0o600)
    return account


def launch(root, feed, timeout, display, delay_ms, restart=False, appimage=None):
    log = root / "muse.log"
    env = os.environ.copy()
    env.pop("MUSE_SHELL", None)
    env["DISPLAY"] = display
    env["GDK_BACKEND"] = env.get("GDK_BACKEND", "x11")
    env["XDG_CONFIG_HOME"] = str(root / "config")
    env["XDG_CACHE_HOME"] = str(root / "cache")
    env["XDG_DATA_HOME"] = str(root / "data")
    env["APPDIR"] = str(root / "appdir")
    env["MUSE_UPDATE_FEED"] = str(feed)
    env["MUSE_UPDATE_DELAY_MS"] = str(delay_ms)
    if restart:
        env["MUSE_UPDATE_RESTART"] = "1"
    else:
        env.pop("MUSE_UPDATE_RESTART", None)
    if appimage is not None:
        env["APPIMAGE"] = str(appimage)
    else:
        env.pop("APPIMAGE", None)
    for name in ("XDG_RUNTIME_DIR",):
        if name in os.environ:
            env[name] = os.environ[name]
    (root / "appdir").mkdir(exist_ok=True)
    handle = log.open("w")
    process = subprocess.Popen([str(APP)], cwd=ROOT, env=env,
                               stdout=handle, stderr=subprocess.STDOUT,
                               start_new_session=True)
    try:
        window = wait_window(env, timeout)
    except Failure:
        # A launch that shows no window: the app's own log is the only evidence
        # that says why, and a CI run cannot reach the runner's temp files.
        handle.flush()
        print("--- the app's own log (last 40 lines) ---")
        for line in log.read_text(errors="replace").splitlines()[-40:]:
            print(line)
        print("--- end of the app's log ---")
        raise
    return process, window, log, env


def stop(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        process.kill()


def press_pane(name, timeout):
    """A Settings pane's tab: a toggle button, not a push button."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        for _, role, label, node in nodes():
            if role in {"toggle button", "button", "push button"} and label == name:
                press(node)
                return
        time.sleep(0.2)
    fail(f"the Settings pane {name!r} did not appear within {timeout:.0f}s")


def open_settings(timeout):
    wait_button("Settings", timeout)
    press(buttons("Settings")[0])
    # The app's own update and policy cards live in Settings' General pane.
    press_pane("General", timeout)
    wait_button(CHECK_LABEL, timeout)


def offer_and_stage(timeout, log_path, delay_ms):
    """Check → offered sentence → Download → the Restart press is on the card."""
    open_settings(timeout)
    press(buttons(CHECK_LABEL)[0])
    if delay_ms >= 800:
        wait_button(BUSY_LABEL, min(10, timeout / 3))
        print(f"  busy step seen: {BUSY_LABEL!r}")
    wait_log(log_path, "muse: update check answered: " + OFFERED, timeout)
    print(f"  the app named the offered build: {OFFERED}…")
    press(wait_button(DOWNLOAD_LABEL, timeout))
    press(wait_button(RESTART_LABEL, timeout))
    print(f"  the card offers {RESTART_LABEL!r} after the download")


def staged_copy(root):
    return root / "cache" / "muse-updates" / STAGED_ASSET


def check_staged(root, asset):
    staged = staged_copy(root)
    if not staged.is_file():
        fail(f"the staged copy is not there: {staged}")
    if staged.read_bytes() != asset.read_bytes():
        fail("the staged copy is not the feed's asset")
    if not staged.stat().st_mode & 0o111:
        fail("the staged copy is not executable")
    print(f"  staged {staged.name} ({staged.stat().st_size} bytes, executable)")


# ---------------------------------------------------------------------- rounds

def offered_round(root, process, log, timeout, delay_ms):
    print("round: offered → busy → staged → restart refused")
    asset = root / "muse-harness.AppImage"
    write_asset(asset, root / "restart-ran")
    offer_and_stage(timeout, log, delay_ms)
    check_staged(root, asset)
    marker = root / "restart-ran"
    time.sleep(3)
    if marker.exists():
        fail("Restart ran the staged asset on a harness copy that must refuse it")
    if process.poll() is not None:
        fail("the app exited after the Restart press")
    print("  Restart was refused: the asset never ran and the app is still up")


def takeover_round(root, timeout, display, delay_ms):
    """The real relaunch: the card's Restart hands over to the staged build."""
    print("round: a real staged takeover")
    work = root / "takeover"
    for name in ("config", "cache", "data", "appdir", "launcher"):
        (work / name).mkdir(parents=True, exist_ok=True)
    shutil.copytree(root / "config", work / "config", dirs_exist_ok=True)
    launcher = work / "launcher" / "Muse.AppImage"
    shutil.copy2(APP, launcher)
    launcher.chmod(0o755)
    marker = work / "ran.txt"
    tag = f"takeover-{os.getpid()}-{int(time.time())}"
    build = stage_build(work, tag)
    app_log = work / "staged-app.log"
    asset = work / "muse-harness.AppImage"
    write_takeover_asset(asset, marker, build, tag, app_log,
                         os.environ.get("LD_LIBRARY_PATH"), window_binary())
    feed = write_feed(asset, work / "feed.json")
    process, window, log, env = launch(work, feed, timeout, display, delay_ms,
                                       restart=True, appimage=launcher)
    try:
        offer_and_stage(timeout, log, delay_ms)
        check_staged(work, asset)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and not marker.exists():
            time.sleep(0.2)
        if not marker.exists():
            fail("the staged asset never ran: no marker was written")
        fields = marker.read_text().strip().splitlines()[-1].split()
        if len(fields) != 5:
            fail(f"the marker is not the staged build's record: {fields!r}")
        seen_tag, staged_path, pid, build_path, build_sha = fields
        print(f"  the staged asset ran and recorded itself: {' '.join(fields)}")
        if seen_tag != tag:
            fail(f"the marker names {seen_tag!r}, not the staged tag {tag!r}")
        if Path(build_path) != build or Path(staged_path) != staged_copy(work):
            fail("the marker does not name the staged asset and build")
        if build_sha != sha256(build):
            fail("the marker's digest is not the staged build's")
        if build_sha == sha256(APP):
            fail("the staged build is byte-for-byte the binary under test")
        print(f"  the staged build is its own copy ({build.name}, sha {build_sha[:12]}) "
              f"and differs from {APP.name}")
        pid = int(pid)
        if pid == process.pid:
            fail("the staged build reported the old process's pid")
        if proc_exe(pid) != str(build):
            fail(f"pid {pid} runs {proc_exe(pid)}, not the staged build {build}")
        print(f"  pid {pid} is running that copy: {proc_exe(pid)}")
        try:
            code = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            fail("the running copy did not exit after the staged build started")
        print(f"  the old copy exited (status {code})")
        if not Path(f"/proc/{pid}").exists():
            fail("the staged build did not stay up when the old copy exited")
        fresh = wait_window(env, timeout, not_before=window)
        print(f"  a fresh shell window came up: {fresh}")
        holder = window_process(env, fresh)
        if holder is None:
            fail("the fresh window does not name the process that owns it")
        if not descends_from(holder, pid):
            fail(f"the fresh window belongs to pid {holder}, not the staged build")
        print(f"  that window belongs to pid {holder}, a child of the staged build")
        text = app_log.read_text(errors="replace") if app_log.is_file() else ""
        identity = build_identity(text)
        if identity is None:
            fail("the staged build's own log never says which build it is\n"
                 + text[-1500:])
        _, seen_build_tag, seen_exe = identity
        if seen_build_tag != tag:
            fail(f"the staged build's log names tag {seen_build_tag!r}, "
                 f"not the staged tag {tag!r}\n" + text[-1500:])
        if Path(seen_exe) != build:
            fail(f"the staged build's log says it runs {seen_exe}, not {build}")
        first = next(line for line in text.splitlines() if line.strip())
        if not first.strip().startswith("muse: build "):
            fail(f"the staged build's first log line is not its build line: {first!r}")
        print(f"  the staged build's own log says which build it is: {first.strip()}")
        old_text = log.read_text(errors="replace") if log.is_file() else ""
        old_identity = build_identity(old_text)
        if old_identity is None:
            fail("the copy it replaced never stated its own build either\n"
                 + old_text[-1500:])
        _, old_tag, old_exe = old_identity
        if old_tag == seen_build_tag or Path(old_exe) == build:
            fail("the staged build's log line does not differ from the one it replaced")
        print(f"  the log it replaced said tag={old_tag!r} exe={old_exe} -- a different build")
        if "muse: opening the shell window" not in text:
            fail("the staged build's own log does not show it opening the window\n"
                 + text[-1500:])
        if "opening the GTK window" in text:
            fail("the staged build fell back to the native window")
        print("  the staged build's log shows it opening the shell window itself")
        if launcher.read_bytes() != asset.read_bytes():
            fail("the launcher copy beside the app was not refreshed to the staged bytes")
        print("  the launcher copy holds the staged bytes")
    finally:
        stop(process)
        for name in ("muse", "muse-window"):
            subprocess.run(["pkill", "-x", name], capture_output=True, check=False)


def failure_round(root, timeout, display):
    print("round: a feed that is not a release")
    work = root / "broken"
    for name in ("config", "cache", "data", "appdir"):
        (work / name).mkdir(parents=True, exist_ok=True)
    shutil.copytree(root / "config", work / "config", dirs_exist_ok=True)
    broken = work / "broken-feed.json"
    broken.write_text("{ not a release }")
    process, _, log, _ = launch(work, broken, timeout, display, 0)
    try:
        open_settings(timeout)
        press(buttons(CHECK_LABEL)[0])
        wait_log(log, "muse: update check answered: Update feed returned "
                      "invalid data.", timeout)
        print("  the card reported the feed failure in the app's own words")
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            if buttons(DOWNLOAD_LABEL):
                fail("a failed check still offered a download")
            time.sleep(0.2)
        print("  no download was offered for the failed feed")
    finally:
        stop(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=float, default=60.0,
                        help="seconds each window step may take (default 60)")
    parser.add_argument("--delay-ms", type=int, default=1200,
                        help="how long the feed answer is paced (default 1200)")
    parser.add_argument("--keep", action="store_true",
                        help="keep the throwaway tree for inspection")
    args = parser.parse_args()

    if not APP.is_file():
        print(f"settings-update-shell: build the app first ({APP} is missing)",
              file=sys.stderr)
        return 2
    # The dev binary needs the toolbox's GTK 4 / WebKitGTK library path. A
    # container or packaged host already has it, so this only re-enters when a
    # seat has the toolbox and the caller did not source it.
    if TOOLBOX_ENV.is_file() and os.environ.get("MUSE_UPDATE_TOOLBOX") != "1":
        command = f'. {TOOLBOX_ENV}; exec {sys.executable} {Path(__file__).resolve()} ' \
                  + " ".join(sys.argv[1:])
        env = dict(os.environ, MUSE_UPDATE_TOOLBOX="1")
        return subprocess.run(["bash", "-c", command], env=env).returncode
    display = os.environ.get("DISPLAY") or os.environ.get("MUSE_DISPLAY") or ":1"
    root = Path(tempfile.mkdtemp(prefix="muse-update-shell-",
                                 dir=os.environ.get("XDG_RUNTIME_DIR")
                                 or os.environ.get("HOME")))
    root.chmod(0o700)
    process = None
    try:
        stop_running_apps()
        seeded_link(root)
        for name in ("cache", "data", "appdir"):
            (root / name).mkdir(exist_ok=True)
        feed = write_feed(_refusal_asset(root), root / "feed.json")
        process, _, log, _ = launch(root, feed, args.timeout, display,
                                    args.delay_ms)
        offered_round(root, process, log, args.timeout, args.delay_ms)
        stop(process)
        process = None
        failure_round(root, args.timeout, display)
        takeover_round(root, args.timeout, display, args.delay_ms)
    except Failure as failure:
        print(f"settings-update-shell: FAIL: {failure}", file=sys.stderr)
        return 1
    finally:
        if process is not None:
            stop(process)
        if args.keep:
            print(f"kept {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    print("settings-update-shell: PASS")
    return 0


def _refusal_asset(root):
    """The offered round's asset, written once and used for its feed."""
    asset = root / "muse-harness.AppImage"
    write_asset(asset, root / "restart-ran")
    return asset


if __name__ == "__main__":
    sys.exit(main())
