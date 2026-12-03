# In-app browser proof

`run.sh` drives the app's own window the way a person does: press **Browser** on
the rail, type an address, press **Open**, then **Back**, **Forward** and
**Reload**. It proves what the page's tests cannot -- that the window opens the
page in a window of its own, navigates, and moves through its history.

Screenshots and `run.log` go to `target/browser-proof/` (or
`BROWSER_PROOF_OUT`): `01-shell` … `09-reload`.

## Prerequisites

- the window built with GTK 3 and WebKitGTK 4.1 -- wry's Linux backend, which
  is the window's engine on every host (the app's state layer is GTK 4 +
  WebKitGTK 6.0; the window is not, and cannot be, in the same process):
  `cargo build --manifest-path apps/muse-window/Cargo.toml --locked`
- `Xvfb`, `xwininfo` (x11-utils), `xkbcomp` (x11-xkb-utils), and `python3-gi` +
  `gir1.2-atspi-2.0`, `at-spi2-core`, `python-xlib` (and a session bus) for the
  driver; the apt package for the last one is `python3-xlib`

## Usage

```sh
scripts/browser-proof/run.sh
```

CI runs exactly this in the `browser-proof` job (`.github/workflows/rust.yml`) as
`dbus-run-session -- ./scripts/browser-proof/run.sh`, and keeps
`target/browser-proof/` as a workflow artifact. `run.sh` also sets the environment an Xvfb seat needs and a desktop supplies
itself (`GDK_BACKEND=x11`, software GL, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
`GTK_MODULES=atk-bridge`, `NO_AT_BRIDGE=0`) when those are unset, so a headless
runner needs no display or accessibility setup beyond the packages above. It
starts its own Xvfb there as well, so the job's status is the driver's and not
a wrapper's.

- `MUSE_WINDOW` -- the window binary (default the debug build)
- `PROOF_ENV` -- an env file sourced first, when GTK/WebKitGTK live in a prefix
  rather than the system (`LD_LIBRARY_PATH`, `PATH`, `DISPLAY`)
- `BROWSER_PROOF_DISPLAY` -- an existing display; unset means `run.sh` starts
  `Xvfb` on a free one (`DISPLAY` is honoured too)
- `BROWSER_PROOF_OUT` -- where the screenshots and the log go

## What it shows

1. the rail opens the Browser page, its address field, and the four controls
   shut until the window says it is open;
2. typing `…/two.html` and pressing Open puts PAGE TWO in a `Muse — Browser`
   window of its own;
3. the site root shows PAGE ONE and the token it was served with;
4. Back shows PAGE TWO; Forward shows PAGE ONE with the **same** token
   (history, not a fresh request); Reload shows PAGE ONE with a **new** token.

Each step is an assertion, not a note: the run fails (exit 1) unless the window
shows the page that step names, so a blank, closed or wrong-page window cannot
pass the job. Reload is checked after the press, so a blank window fails too.
The address is checked the same way before each **Open**: the field has to hold
the URL the step typed, or the run stops with the field's contents and the tree
around it. XTEST keystrokes report nothing, so reading the field back is the
only thing that can tell an address that landed from one that went nowhere.

The address is typed with XTEST: WebKitGTK's current AT-SPI tree serves `Text`
but no `EditableText` on HTML text fields, so `set_text_contents` is tried and
the keystrokes are the fallback (see `scripts/at-spi-probe.py`). The field is
read back through that `Text` interface where the tree has it; where it does
not -- the CI runner's newer WebKit exports none, which used to log "address
field now holds None" and press Open anyway -- the driver selects the field and
reads the **CLIPBOARD** instead. A seat that reads the field fine can exercise
the clipboard path with `BROWSER_PROOF_NO_ATSPI_TEXT=1`.

Roles are matched by meaning, not by one spelling: newer at-spi2-core names the
rail's control `button` where this seat's says `push button` (and `text box`
where it says `entry`), and it answers an empty `GetRoleName` for most nodes, so
the driver maps the numeric `GetRole` when no name comes back. Reproduce either
condition on a seat that does not have it with
`BROWSER_PROOF_ARIA_ROLE_WORDS=1` and `BROWSER_PROOF_IGNORE_ROLE_NAMES=1`.

## Displays without xkbcomp

Xorg hard-codes `/usr/bin/xkbcomp`. `xvfb-in-namespace.sh` runs `Xvfb` directly
where the host has that binary, and otherwise falls back to `unshare -Urm` with an
overlay over `/usr` that puts `xkbcomp` from `X_PREFIX` (default
`$HOME/ubuntu-x`) there -- namespace-local, with no root on the host.
