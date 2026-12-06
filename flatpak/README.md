# Flatpak packaging

`org.kythos.UnofficialMuseForLinux.json` packages the app for
Flatpak against the GNOME 51 runtime (GTK 4 + WebKitGTK 6.0 come
from the runtime, so none of the AppImage's WebKit helper staging
or path patching applies). 51 is the first runtime whose pinned
`rust-stable` extension (1.98) can compile this tree: 48's was
1.89, where `atomic_try_update` is still unstable. Build with
`scripts/build-flatpak.sh`
(locally) or the dispatch-only **Flatpak** GitHub workflow; both
vendor the crates from `Cargo.lock` first because the sandbox
build is offline.

Layout choices, all deliberate:

- The installed id is `org.kythos.UnofficialMuseForLinux`. The app's own GTK
  id is `org.kythos.MuseLinux`, and a sandbox only accepts a11y-bus and
  portal names derived from its own id, so inside the bundle the app answers
  `FLATPAK_ID` instead (`application_id` in `apps/muse/src/main.rs`).
- The bundle ships `muse`, `muse-reminder-runner` and `muse-window`. The
  window is built in the sandbox from `apps/muse-window` against the
  runtime's own GTK 3 and WebKitGTK 4.1 (the same pairing the AppImage
  carries), with its crates vendored separately because it is its own
  workspace, so the Flatpak opens the shell window rather than the app's
  GTK 4 fallback.
- The four account sidecar scripts install to
  `/app/usr/share/unofficial-muse-for-linux/account/` — the same
  `usr/share/...` shape the AppImage uses, because the app finds
  them by walking the executable's ancestors for that path. The
  Python bridge environment is not bundled (same as the AppImage);
  it is created per-user by the account setup flow, inside the
  app's per-user data directory.
- No `GDK_BACKEND` pin: the AppImage pins X11 through its
  linuxdeploy GTK hook; the Flatpak asks for Wayland with an X11
  fallback and lets GTK choose.
- Finish args: `--socket=session-bus` because the Computer
  Control page connects to the session-bus socket path directly
  (the RemoteDesktop portal conversation rides it), and
  `--filesystem=home` because the Local host page and the Files
  view exist to reach folders the user grants — the app gates
  every access behind its own grants, the same trust shape as
  the unsandboxed AppImage. This is a personal bundle, not a
  Flathub submission.

Proven on this seat (Dec 6, 2026): the bundle builds against the
GNOME 51 SDK (rust-stable 1.98), installs with
`flatpak install --user`, and launches. The launch opens the shell
window (`muse-window`, the React sign-in page) rather than the GTK 4
fallback, and the log carries no portal refusal. The first launch
did abort — every WebKit web process was refused as
`Invalid sandbox a11y own name` because the build answered GTK's
own id, and GTK died on the broken a11y connection — which is what
the `FLATPAK_ID` change above fixes.

Not yet proven: pressing **Connect** inside the sandbox (the
runtime carries python3 3.14 with a working `venv`, but no `git`,
so the pinned installer cannot run there as written; the app's own
setup flow is the path to check), and portal device grants inside
the sandbox.
