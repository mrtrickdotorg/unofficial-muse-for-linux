"""Window control with libX11 and the stdlib only: no xdotool needed.

    x11-window.py close <win>        ask the client to close (WM_DELETE_WINDOW)
    x11-window.py raise <win>        activate and raise it (EWMH _NET_ACTIVE_WINDOW)
    x11-window.py unminimize <win>   ICCCM WM_CHANGE_STATE -> NormalState, then map/raise
    x11-window.py desktop <win> [n]  EWMH _NET_WM_DESKTOP (n, or "all" for every
                                     desktop); a window the window manager put
                                     on another desktop stays unmapped here, and
                                     that is not a dead window

A window the window manager kept hidden cannot be clicked or captured; close
also matters for the web views, which open on top of the app's sidebar.

    DISPLAY=:1 python3 scripts/x11-window.py raise 0x3000004
"""
import ctypes
import ctypes.util
import sys
import time

x11 = ctypes.CDLL(ctypes.util.find_library("X11"))
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XInternAtom.restype = ctypes.c_ulong
x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int,
                           ctypes.c_long, ctypes.c_void_p]
x11.XMapRaised.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XRaiseWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XFlush.argtypes = [ctypes.c_void_p]


class ClientMessage(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong),
                ("send_event", ctypes.c_int), ("display", ctypes.c_void_p),
                ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                ("format", ctypes.c_int), ("l", ctypes.c_long * 5)]


class Event(ctypes.Union):
    _fields_ = [("xclient", ClientMessage), ("pad", ctypes.c_long * 24)]


CLIENT_MESSAGE = 33
SUBSTRUCTURE_REDIRECT = 1 << 20
SUBSTRUCTURE_NOTIFY = 1 << 19


def send(display, target, event_mask, message_type, values):
    event = Event()
    event.xclient.type = CLIENT_MESSAGE
    event.xclient.window = target
    event.xclient.message_type = message_type
    event.xclient.format = 32
    for index, value in enumerate(values):
        event.xclient.l[index] = value
    x11.XSendEvent(display, target, False, event_mask, ctypes.byref(event))
    x11.XFlush(display)


def send_root(display, client, message_type, values):
    """Send a root-targeted EWMH/ICCCM request about `client`.

    The event goes to the root window, but its `window` field names the client:
    a message whose window field is the root describes no window at all, which
    is why an activation or de-iconify sent that way changes nothing.
    """
    event = Event()
    event.xclient.type = CLIENT_MESSAGE
    event.xclient.window = client
    event.xclient.message_type = message_type
    event.xclient.format = 32
    for index, value in enumerate(values):
        event.xclient.l[index] = value
    x11.XSendEvent(display, x11.XDefaultRootWindow(display), False,
                   SUBSTRUCTURE_REDIRECT | SUBSTRUCTURE_NOTIFY, ctypes.byref(event))
    x11.XFlush(display)


def main():
    if len(sys.argv) < 3:
        raise SystemExit(
            "usage: x11-window.py close|raise|unminimize|desktop <window-id> [n|all]"
        )
    action = sys.argv[1]
    window = int(sys.argv[2], 0)
    display = x11.XOpenDisplay(None)
    if not display:
        raise SystemExit("cannot open display")
    root = x11.XDefaultRootWindow(display)
    atom = lambda name: x11.XInternAtom(display, name, False)
    if action == "close":
        send(display, window, 0, atom(b"WM_PROTOCOLS"),
             [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0])
    elif action == "raise":
        send_root(display, window, atom(b"_NET_ACTIVE_WINDOW"), [2, 0, 0, 0, 0])
        x11.XRaiseWindow(display, window)
        x11.XFlush(display)
    elif action == "unminimize":
        # ICCCM: WM_CHANGE_STATE NormalState de-iconifies a managed window.
        send_root(display, window, atom(b"WM_CHANGE_STATE"), [1, 0, 0, 0, 0])
        x11.XMapRaised(display, window)
        x11.XFlush(display)
    elif action == "desktop":
        # EWMH: a window on another desktop is not mapped, and no activation
        # request maps it. 0xFFFFFFFF makes it stay on every desktop.
        wanted = sys.argv[3] if len(sys.argv) > 3 else "0"
        value = 0xFFFFFFFF if wanted == "all" else int(wanted, 0)
        send_root(display, window, atom(b"_NET_WM_DESKTOP"), [value, 2, 0, 0, 0])
    else:
        raise SystemExit(
            "usage: x11-window.py close|raise|unminimize|desktop <window-id> [n|all]"
        )
    time.sleep(0.3)
    print(action, hex(window))


main()
