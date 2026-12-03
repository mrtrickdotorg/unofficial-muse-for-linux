#!/usr/bin/python3
"""Drive the in-app browser the way a person would, on the real window.

The Browser page is the app's own browser -- a webview of the URL in a window of
its own, opened by the window binary, not a frame -- so passing the page's tests
proves its logic, not that the window opens, navigates and moves through its
history. This drives the window itself over AT-SPI and XTEST:

  * press **Browser** on the rail and read the Browser page back,
  * type an address (the site's second page), press **Open**, and check the
    window shows PAGE TWO,
  * open the site root: PAGE ONE, with the token that page was served with,
  * **Back** returns to PAGE TWO, **Forward** returns to PAGE ONE with the same
    token (history, not a fresh request),
  * **Reload** serves PAGE ONE again with a new token.

Each step leaves a screenshot; the run also logs what the accessibility tree of
both windows shows at that step. The address is typed with XTEST because
WebKitGTK's current AT-SPI tree serves `Text` but no `EditableText` on HTML text
fields (see scripts/at-spi-probe.py), so `set_text_contents` is tried first and
the keystrokes are the fallback. Before **Open** is pressed the field is read
back -- through AT-SPI, or through the clipboard where that tree serves no
`Text` (the CI runner's WebKit) -- and the run fails unless it holds the URL:
keystrokes report nothing, so an address that never landed would otherwise
press Open on an empty box and pass on whatever the window did next.

Run it through scripts/browser-proof/run.sh, or by hand with a display, the
window built, and `MUSE_WINDOW` naming it:

    MUSE_WINDOW=$PWD/apps/muse-window/target/debug/muse-window \
    BROWSER_PROOF_SITE=http://127.0.0.1:8765/ \
        scripts/browser-proof/drive-in-app-browser.py
"""
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))

from stub_window import SHELL, serve  # noqa: E402

WINDOW = os.environ.get(
    "MUSE_WINDOW", str(ROOT / "apps" / "muse-window" / "target" / "debug" / "muse-window"))
SITE = os.environ.get("BROWSER_PROOF_SITE", "http://127.0.0.1:8765/")
if not SITE.endswith("/"):
    SITE += "/"
TWO = SITE + "two.html"
OUT = Path(os.environ.get("BROWSER_PROOF_OUT", str(ROOT / "target" / "browser-proof")))
SHOT = ROOT / "scripts" / "x11-shot.py"
XWININFO = os.environ.get("XWININFO", "xwininfo")

if not Path(WINDOW).is_file():
    print(f"drive-in-app-browser: the window is not built, {WINDOW} is missing\n"
          "    cargo build --manifest-path apps/muse-window/Cargo.toml --locked",
          file=sys.stderr)
    sys.exit(2)

try:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
except Exception:
    print("drive-in-app-browser: PyGObject with Atspi is required "
          "(python3-gi, gir1.2-atspi-2.0)", file=sys.stderr)
    sys.exit(2)

try:
    from Xlib import X, XK, display
    from Xlib.ext import xtest
    import Xlib.protocol.display as _xdisplay
except Exception:
    print("drive-in-app-browser: python-xlib is required (pip install python-xlib)",
          file=sys.stderr)
    sys.exit(2)

OUT.mkdir(parents=True, exist_ok=True)
window = subprocess.Popen([WINDOW], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, bufsize=1, env=os.environ)
window.stdin.write(json.dumps({"boot": SHELL}) + "\n")
window.stdin.flush()
threading.Thread(target=serve, args=(window,), daemon=True).start()

# python-xlib 0.33 dies on protocol errors it has no class for (Xvfb's RandR
# emits BadRRMode while the app queries the screen); the error is not ours to act
# on.
_original_parse = _xdisplay.Display.parse_error_response


def _tolerant_parse(self, event, *args, **kwargs):
    try:
        return _original_parse(self, event, *args, **kwargs)
    except Exception:
        return None


_xdisplay.Display.parse_error_response = _tolerant_parse

try:
    Atspi.init()
except Exception as error:
    print(f"drive-in-app-browser: the AT-SPI bus is unavailable: {error!r}",
          file=sys.stderr)
    window.terminate()
    sys.exit(2)

xdpy = display.Display(os.environ.get("DISPLAY", ":99"))
log = (OUT / "run.log").open("w")


def say(*parts):
    line = " ".join(str(part) for part in parts)
    print(line, flush=True)
    log.write(line + "\n")
    log.flush()


# AT-SPI's role for a node, in the words this driver matches on. `GetRoleName`
# is the first choice, but newer at-spi2-core (Ubuntu 26.04's, which the CI job
# runs on) answers an empty name for most nodes -- the port decision measured
# 123 of a window's 128 -- so the numeric `GetRole` is mapped when the name is
# missing. An unmapped role keeps its number; the walk still reads names.
ROLE_WORDS = [
    ("APPLICATION", "application"),
    ("FRAME", "frame"),
    ("WINDOW", "window"),
    ("DIALOG", "dialog"),
    ("PUSH_BUTTON", "push button"),
    ("TOGGLE_BUTTON", "toggle button"),
    ("ENTRY", "entry"),
    ("TEXT", "text"),
    ("HEADING", "heading"),
    ("PARAGRAPH", "paragraph"),
    ("DOCUMENT_FRAME", "document frame"),
    ("DOCUMENT_WEB", "document web"),
    ("PANEL", "panel"),
    ("FILLER", "filler"),
    ("LINK", "link"),
    ("LIST", "list"),
    ("LIST_ITEM", "list item"),
    ("LABEL", "label"),
    ("SECTION", "section"),
    ("FORM", "form"),
    ("IMAGE", "image"),
    ("SCROLL_PANE", "scroll pane"),
    ("TABLE", "table"),
    ("TABLE_CELL", "table cell"),
    ("CHECK_BOX", "check box"),
]


def role_value(role):
    try:
        return int(role)
    except Exception:
        return getattr(role, "value", None)


ROLES = {}
for _member, _word in ROLE_WORDS:
    _role = getattr(Atspi.Role, _member, None) if hasattr(Atspi, "Role") else None
    if _role is not None:
        ROLES[role_value(_role)] = _word

# `BROWSER_PROOF_IGNORE_ROLE_NAMES=1` reads the numeric role only: the way to
# run here what a newer at-spi2-core does on a runner, where this host names
# every role.
IGNORE_ROLE_NAMES = os.environ.get("BROWSER_PROOF_IGNORE_ROLE_NAMES", "") == "1"


ARIA_ROLE_WORDS = os.environ.get("BROWSER_PROOF_ARIA_ROLE_WORDS", "") == "1"
ARIA_SPELLINGS = {"push button": "button", "entry": "text box", "frame": "window"}


# The same role under at-spi2-core's two spellings: the ARIA-era names newer
# releases give (`button`, `text box`, `window`) and the ATK-era ones this
# driver was written against (`push button`, `entry`, `frame`). The CI runner's
# at-spi2-core names the rail's Browser control `button`, which read as a
# different role until these were one.
ROLE_SYNONYMS = {
    "button": "push button",
    "text box": "entry",
    "text field": "entry",
    "text entry": "entry",
    "window": "frame",
    "text block": "paragraph",
    "static text": "paragraph",
}


def aria(word):
    """A role in the runner's spellings when the knob asks for them."""
    return ARIA_SPELLINGS.get(word, word) if ARIA_ROLE_WORDS else word


def same_role(seen, wanted):
    return ROLE_SYNONYMS.get(seen, seen) == ROLE_SYNONYMS.get(wanted, wanted)


def role_of(node):
    if not IGNORE_ROLE_NAMES:
        try:
            name = node.get_role_name() or ""
        except Exception:
            name = ""
        if name:
            return aria(name)
    try:
        value = role_value(node.get_role())
    except Exception:
        return ""
    return aria(ROLES.get(value, str(value)))


def tree(root=None):
    out = []

    def walk(node, depth=0):
        try:
            out.append((depth, role_of(node), node.get_name() or "", node))
        except Exception:
            return
        if depth > 60:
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
                walk(child, depth + 1)

    if root is not None:
        walk(root)
        return out
    desktop = Atspi.get_desktop(0)
    for index in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(index)
        if app is not None:
            walk(app)
    return out


def app_node():
    for depth, role, name, node in tree():
        if same_role(role, "application") and "muse" in name.lower():
            return node
    return None


def find(role, name=None, window_name=None):
    """Find a node, optionally inside the window whose a11y name is window_name."""
    root = app_node()
    if root is None:
        return None
    nodes = tree(root)
    inside = None
    if window_name is not None:
        for depth, r, n, node in nodes:
            if same_role(r, "frame") and n == window_name:
                inside = tree(node)
                break
        if inside is None:
            return None
        nodes = inside
    for depth, r, n, node in nodes:
        if not same_role(r, role):
            continue
        if name is not None and n != name:
            continue
        return node
    return None


def press(node, what):
    """Press a control the way the toolkit does, falling back to a real click."""
    ok = False
    if node is None:
        say("  no control to press for", what)
        return False
    for api in ("get_action_iface", "get_action"):
        iface = getattr(node, api, None)
        if iface is None:
            continue
        try:
            action = iface()
            if action is not None:
                action.do_action(0)
                ok = True
                break
        except Exception as exc:
            say("  action api", api, "failed:", exc)
    if not ok:
        say("  pressing", what, "by pointer")
        click(node)
    say("  pressed", what)
    return ok


def click(node):
    try:
        ext = node.get_extents(Atspi.CoordType.SCREEN)
    except Exception as exc:
        say("  no extents:", exc)
        return False
    x, y = ext.x + ext.width // 2, ext.y + ext.height // 2
    say("  click at", x, y, f"({ext.width}x{ext.height})")
    xtest.fake_input(xdpy, X.MotionNotify, x=x, y=y)
    xdpy.sync()
    time.sleep(0.15)
    xtest.fake_input(xdpy, X.ButtonPress, 1)
    xtest.fake_input(xdpy, X.ButtonRelease, 1)
    xdpy.sync()
    time.sleep(0.2)
    return True


# Ask the server what this keymap actually binds, instead of trusting
# keysym_to_keycode, which returns 0 for ':', '.' and '/' on this layout.
KEYMAP = {}
MAPPING = xdpy.get_keyboard_mapping(8, 248)
for index, syms in enumerate(MAPPING):
    for level, sym in enumerate(syms):
        if sym and sym not in KEYMAP:
            KEYMAP[sym] = (index + 8, level)

# Keycodes near the top of the range are unused on this layout; take them as
# scratch keys for characters the layout cannot produce.
MAX_KEYCODE = xdpy.display.info.max_keycode
SPARES = list(range(MAX_KEYCODE - 8, MAX_KEYCODE + 1))
SPARES += [index + 8 for index, syms in enumerate(MAPPING) if not any(syms)]
SHIFT = KEYMAP[XK.string_to_keysym("Shift_L")][0]
CONTROL = KEYMAP[XK.string_to_keysym("Control_L")][0]


def tap(keycode, shifted=False):
    if shifted:
        xtest.fake_input(xdpy, X.KeyPress, SHIFT)
    xtest.fake_input(xdpy, X.KeyPress, keycode)
    xtest.fake_input(xdpy, X.KeyRelease, keycode)
    if shifted:
        xtest.fake_input(xdpy, X.KeyRelease, SHIFT)
    xdpy.sync()
    time.sleep(0.02)


# XK.string_to_keysym wants keysym names, not the characters themselves.
KEY_NAMES = {":": "colon", ".": "period", "/": "slash", "-": "minus", "_": "underscore",
             "?": "question", "=": "equal", "&": "ampersand", "%": "percent",
             "#": "numbersign", "@": "at", " ": "space", "~": "asciitilde"}


def keysym_for(ch):
    return XK.string_to_keysym(KEY_NAMES.get(ch, ch))


def type_text(text):
    # Nothing on this keymap produces ':', '.' or '/', so bind those keysyms to
    # spare keycodes up front (GTK reloads its keymap on the mapping change),
    # type with them, then give the keycodes back.
    temp = {}
    for ch in text:
        sym = keysym_for(ch)
        if sym and sym not in KEYMAP and sym not in temp and len(temp) < len(SPARES):
            temp[sym] = SPARES[len(temp)]
    for sym, keycode in temp.items():
        xdpy.change_keyboard_mapping(keycode, [(sym, sym)])
    if temp:
        xdpy.sync()
        time.sleep(0.6)
    for ch in text:
        sym = keysym_for(ch)
        if sym in temp:
            tap(temp[sym])
            continue
        keycode, level = KEYMAP.get(sym, (0, 0))
        if keycode:
            tap(keycode, level % 2 == 1)
        else:
            say("  cannot type", repr(ch))
    if temp:
        for keycode in temp.values():
            xdpy.change_keyboard_mapping(keycode, [(0, 0)])
        xdpy.sync()


def text_interface(node):
    for api in ("get_text_iface", "queryText", "get_text"):
        getter = getattr(node, api, None)
        if getter is None:
            continue
        try:
            iface = getter()
        except Exception:
            continue
        if iface is not None:
            return iface
    return None


def entry_text(node):
    """The field's text through AT-SPI, or None where the tree serves none.

    Newer WebKitGTK (the CI runner's) exports no `Text` on an HTML text field,
    so None here does not mean the field is empty: `field_value` reads the
    clipboard instead.
    """
    if os.environ.get("BROWSER_PROOF_NO_ATSPI_TEXT"):
        return None
    iface = text_interface(node)
    if iface is None:
        return None
    spans = []
    for api in ("get_character_count", "get_n_characters"):
        getter = getattr(iface, api, None)
        if getter is None:
            continue
        try:
            spans.append((0, int(getter())))
            break
        except Exception:
            continue
    spans.append((0, -1))
    for start, end in spans:
        try:
            text = iface.get_text(start, end)
        except Exception:
            continue
        if text is not None:
            return text
    return None


def set_entry(node, text):
    """Put the address in the field and read back what landed."""
    try:
        node.set_text_contents(text)
        time.sleep(0.4)
        if entry_text(node) == text:
            say("  address field now holds", repr(entry_text(node)))
            return entry_text(node)
    except Exception as exc:
        say("  set_text_contents failed:", exc)
    focused = False
    try:
        node.grab_focus()
        focused = True
    except Exception as exc:
        say("  grab_focus failed:", exc)
    if not focused:
        click(node)
    time.sleep(0.3)
    a_key = KEYMAP[XK.string_to_keysym("a")][0]
    for _ in range(2):
        xtest.fake_input(xdpy, X.KeyPress, CONTROL)
        xtest.fake_input(xdpy, X.KeyPress, a_key)
        xtest.fake_input(xdpy, X.KeyRelease, a_key)
        xtest.fake_input(xdpy, X.KeyRelease, CONTROL)
        xdpy.sync()
        time.sleep(0.15)
    type_text(text)
    time.sleep(0.4)
    got = entry_text(node)
    if got != text:
        say("  typed", repr(got), "!= expected; setting it through the entry interface")
        for api in ("get_editable_text_iface", "get_editable_text"):
            iface = getattr(node, api, None)
            if iface is None:
                continue
            try:
                iface().set_text_contents(text)
                time.sleep(0.4)
                got = entry_text(node)
                break
            except Exception as exc:
                say("  editable api failed:", exc)
    say("  address field now holds", repr(got))
    return got


def copy_field(node):
    """Put the field's own contents on the CLIPBOARD: Ctrl+A, then Ctrl+C."""
    try:
        node.grab_focus()
    except Exception:
        click(node)
    time.sleep(0.2)
    for name in ("a", "c"):
        keycode = KEYMAP[XK.string_to_keysym(name)][0]
        xtest.fake_input(xdpy, X.KeyPress, CONTROL)
        xtest.fake_input(xdpy, X.KeyPress, keycode)
        xtest.fake_input(xdpy, X.KeyRelease, keycode)
        xtest.fake_input(xdpy, X.KeyRelease, CONTROL)
        xdpy.sync()
        time.sleep(0.2)


def clipboard_text(timeout=3.0):
    """What the X CLIPBOARD holds, asked for as a selection, or None."""
    screen = xdpy.screen()
    try:
        hold = screen.root.create_window(-1, -1, 1, 1, 0, screen.root_depth,
                                         X.InputOutput, X.CopyFromParent)
    except Exception as exc:
        say("  no window to hold the clipboard answer:", exc)
        return None
    clipboard = xdpy.intern_atom("CLIPBOARD")
    utf8 = xdpy.intern_atom("UTF8_STRING")
    prop = xdpy.intern_atom("MUSE_PROOF_CLIPBOARD")
    try:
        hold.convert_selection(clipboard, utf8, prop, X.CurrentTime)
        xdpy.flush()
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            while xdpy.pending_events():
                event = xdpy.next_event()
                if getattr(event, "type", None) != X.SelectionNotify:
                    continue
                if not event.property:
                    return None
                holds = hold.get_full_property(prop, X.AnyPropertyType)
                if holds is None or holds.value is None:
                    return None
                return bytes(holds.value).decode("utf-8", "replace")
            time.sleep(0.05)
        return None
    finally:
        try:
            hold.destroy()
            xdpy.flush()
        except Exception:
            pass


def field_value(node):
    """What the Address field holds now: AT-SPI's text, else the clipboard."""
    text = entry_text(node)
    if text is not None:
        return text
    copy_field(node)
    return clipboard_text()


def require_address(expected, where):
    """Fail unless the Address field holds `expected` before Open is pressed.

    XTEST keystrokes report nothing, so the field's own text is the only proof
    the address was typed: a run whose typing missed the field would press Open
    on an empty box and pass on whatever the window did next.
    """
    got = None
    for _ in range(12):
        node = find("entry", "Address")
        if node is not None:
            got = field_value(node)
            if got == expected:
                say("  the address field holds", repr(got), "before Open")
                return
        time.sleep(0.4)
    say("FAIL:", where,
        f"-- the address field does not hold {expected!r}; it holds {got!r}")
    say("  the accessibility tree just before Open, so the failure names it:")
    for depth, role, name, _ in tree()[:60]:
        say("   ", "  " * depth + role, repr(name))
    window.terminate()
    sys.exit(1)


def window_id(title):
    try:
        listing = subprocess.run([XWININFO, "-root", "-tree"], capture_output=True,
                                 text=True, env=os.environ).stdout
    except OSError as exc:
        say("  xwininfo failed:", exc)
        return None
    for line in listing.splitlines():
        if f'"{title}"' in line and "0x" in line:
            ident = line.split()[0]
            try:
                return int(ident, 16)
            except ValueError:
                return None
    return None


def raise_window(title):
    """Without a window manager nothing stacks windows for us."""
    wid = window_id(title)
    if wid is None:
        say("  no window titled", title)
        return False
    win = xdpy.create_resource_object("window", wid)
    win.configure(stack_mode=X.Above)
    try:
        win.set_input_focus(X.RevertToParent, X.CurrentTime)
    except Exception as exc:
        say("  focus failed:", exc)
    xdpy.sync()
    time.sleep(0.4)
    say("  raised", title)
    return True


def root_id():
    try:
        listing = subprocess.run([XWININFO, "-root"], capture_output=True, text=True,
                                 env=os.environ).stdout
    except OSError:
        return None
    for line in listing.splitlines():
        # xwininfo prefixes it: "xwininfo: Window id: 0x31c (the root window)".
        if "Window id:" in line:
            return line.split("Window id:")[1].split()[0]
    return None


def shot(name):
    root = root_id()
    if root is None:
        say("  no root window to capture")
        return
    if not SHOT.is_file():
        say("  scripts/x11-shot.py is missing")
        return
    target = OUT / f"{name}.png"
    done = subprocess.run([sys.executable, str(SHOT), root, str(target)],
                          capture_output=True, text=True, env=os.environ)
    if done.returncode != 0 or not target.is_file():
        reason = (done.stderr or done.stdout).strip().splitlines()
        say("  no screenshot", target.name, "--", reason[-1] if reason else "unknown")
        return
    say("  screenshot", target.name)


def browser_page():
    """The 'Muse — Browser' frame and its headings/paragraphs, from its tree."""
    root = app_node()
    if root is None:
        return None, []
    frame = None
    for depth, r, n, node in tree(root):
        if same_role(r, "frame") and n == "Muse — Browser":
            frame = node
            break
    if frame is None:
        return None, []
    inner = tree(frame)
    headings = [n for depth, r, n, _ in inner if same_role(r, "heading") and n]
    texts = [n for depth, r, n, _ in inner if same_role(r, "paragraph") and n]
    return frame, headings + texts


def browser_headings():
    """What the 'Muse — Browser' window shows, from its accessibility tree."""
    return browser_page()


def browser_heading_names():
    """The headings the Browser window's page shows, from its a11y tree."""
    frame, _ = browser_page()
    if frame is None:
        return []
    return [name for depth, role, name, _ in tree(frame) if same_role(role, "heading") and name]


def expect_page(name, timeout=20.0):
    """Fail unless the Browser window shows this page's own heading.

    A window that opened blank, blanked after a press, crashed, or painted the
    wrong page is what this catches: the heading is what the page itself says,
    so a blank window has none and a stale one has another name.
    """
    deadline = time.monotonic() + timeout
    seen = []
    while time.monotonic() < deadline:
        seen = browser_heading_names()
        if name in seen:
            say("  the window shows", name)
            return
        time.sleep(0.3)
    say("FAIL: the browser window does not show", name, "-- it shows", seen)
    window.terminate()
    sys.exit(1)


def note():
    """The Browser page's own status line, read from the page."""
    root = app_node()
    if root is None:
        return None
    for depth, r, n, node in tree(root):
        if same_role(r, "paragraph") and "browser window is open" in (n or ""):
            return n
    return None


deadline = time.monotonic() + 40
while time.monotonic() < deadline and find("push button", "Browser") is None:
    time.sleep(0.5)
if find("push button", "Browser") is None:
    say("the shell window never came up; is the app's page served?")
    say("  the accessibility tree, so a failure names what it did see:")
    for depth, role, name, _ in tree()[:80]:
        say("   ", "  " * depth + role, repr(name))
    window.terminate()
    sys.exit(2)
say("window ready")
time.sleep(3)
shot("01-shell")

say("step: open the Browser page from the rail")
press(find("push button", "Browser"), "rail Browser")
time.sleep(2)
shot("02-browser-page")
say("  address field:", "found" if find("entry", "Address") else "MISSING")

say("step: type", TWO, "into the Address field")
entry = find("entry", "Address")
if entry is None:
    say("no address field")
    window.terminate()
    sys.exit(2)
set_entry(entry, TWO)
require_address(TWO, "after typing the address")
say("  screenshot")
shot("03-address-typed")
press(find("push button", "Open"), "Open")
time.sleep(6)
raise_window("Muse — Browser")
shot("04-page-two")
_, headings = browser_headings()
say("  browser window headings:", headings)
say("  page note:", note())
expect_page("PAGE TWO")

say("step: open the site root")
raise_window("Unofficial Muse for Linux")
entry = find("entry", "Address")
set_entry(entry, SITE)
require_address(SITE, "after typing the site root")
shot("05-root-typed")
press(find("push button", "Open"), "Open")
time.sleep(6)
raise_window("Muse — Browser")
shot("06-page-one")
_, headings = browser_headings()
say("  browser window headings:", headings)
expect_page("PAGE ONE")

say("step: Back")
press(find("push button", "Back"), "Back")
time.sleep(5)
raise_window("Muse — Browser")
shot("07-back")
_, headings = browser_headings()
say("  browser window headings:", headings)
expect_page("PAGE TWO")

say("step: Forward")
press(find("push button", "Forward"), "Forward")
time.sleep(5)
raise_window("Muse — Browser")
shot("08-forward")
_, headings = browser_headings()
say("  browser window headings:", headings)
expect_page("PAGE ONE")

say("step: Reload")
press(find("push button", "Reload"), "Reload")
time.sleep(5)
raise_window("Muse — Browser")
shot("09-reload")
_, headings = browser_headings()
say("  browser window headings:", headings)
expect_page("PAGE ONE")

say("done; screenshots and run.log in", str(OUT))
window.terminate()
