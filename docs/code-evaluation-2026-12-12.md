# Code evaluation — unofficial Muse for Linux (2026-12-12)

Evaluated at `0bc68ca` (rebased on `origin/main`, clean tree). Scope: the Rust workspace
(`apps/muse`, `apps/muse-window`, `crates/*`), the React page (`apps/muse/ui`), and the Python
adapter/bridge (`scripts/`). Method: metrics pass over the tree, targeted reading of the
security- and state-bearing modules, the offline gates, and the live command/AT-SPI walks
recorded in [the 16.0 review](endo-16.0-parity-review.md).

## Size and shape

| Layer | Lines | Notes |
|---|---|---|
| Rust workspace | 60,366 | `webui.rs` alone is 9,827; `muse-account` 4,758; `app.rs` 3,428 |
| React page | 19,869 | 29 test files, 319 tests |
| Python (scripts) | 11,036 | bridge, login helper, host, tests (275) |
| Docs | 578,630 | `feature-parity.md` is 191 KB in one table |

Tests: **320** in the `muse` bin, ~300 across the crates, **319** web, **275** Python. No
`#[ignore]`d tests remain.

## What the code does well

- **Production paths do not unwrap.** Outside `#[cfg(test)]` and the test-only `tests/` files,
  the tree has one `.unwrap()` (in `local_host.rs`) and a handful of `expect` in `build.rs` and
  the shell's argument parsing. Panic-shaped code is (almost entirely) test code.
- **The bridge is defensive by construction.** `command.env_clear()` before spawning the pinned
  adapter; every op has a strict key allowlist; the source tree carries a hash manifest recomputed
  per client (`setup-account-bridge.sh`), so a modified pin fails closed; the route table is never
  vendored.
- **Filesystem capability is real capability discipline.** `openat2` with `RESOLVE_*` flags and
  `O_NOFOLLOW` in `muse-linux-core`/`muse-local-tools`; grants are descriptor-pinned; the broker
  refuses outside its roots.
- **Updates verify what they run.** `update.rs` parses the feed's `sha256:` digest, refuses a feed
  without one, and stages only after the digest matches.
- **The window cannot be navigated off its own documents** (`shell_navigation_allowed`), and the
  page is served from an inlined document, not a remote origin.
- **Bounded state.** The archived-session ledger (200), announced-run ledger (200), and transcript
  caps are explicit rather than "unbounded until it hurts".
- **Cheap, observable reads.** Live snapshots answered in 12–500 µs; account-backed reads leave
  the main loop and land in 0.5–2.3 s; every one is logged content-free in `op-timing.log`.

## Findings

### S1 — fixed during this evaluation

1. **A page Send aborted the process.** `web_send` held a `RefCell` composer guard across the
   dispatch; `send_text_scoped` re-borrowed it (`app.rs:2187`, "RefCell already borrowed", a
   non-unwinding panic). Fixed in `0bc68ca` by scoping the guard, with a regression test. **The
   class is not fixed**: 206 `borrow_mut()` sites in the app and no rule about guards that
   outlive a call. Recommendation: treat "a guard may not be alive across a call into `Chat`" as a
   review rule, and prefer `try_borrow` in the outermost handlers so a future re-entry degrades to
   a sentence instead of an abort.

2. **The installed adapter can silently lag the pinned routes.** This seat ran `7419708` (259
   routes) while the tree pinned `7794a4e` (270): two 16.0 reads failed with "gateway request
   failed", indistinguishable from a service refusal. Re-installing fixed it; the installer now
   names an existing prefix instead of answering `EEXIST`. Recommendation: a CI job that compares
   the installer's `SOURCE_COMMIT` with `routes.json`'s method count and with the pin's own
   `docs/PROTOCOL.md`, plus a `muse --doctor` line that prints the installed commit.

### S2 — structural risks worth scheduling

3. **`webui.rs` is a god module**: 9,827 lines, 235 functions, 120 inline tests — the command
   table, every page's payload, the mocks, and the tests in one file. Splitting per page
   (`webui/chat.rs`, `webui/feed.rs`, …) with a shared ticket/dispatch core would halve the cost
   of every future page change.

4. **Error flattening loses the reason.** `ErrorCode::BridgeFailure` renders one sentence
   ("The community account gateway request failed."), which is what made the stale pin look like a
   service answer. The adapter already knows the HTTP status; carrying `{status, route}` into the
   sentence would have named this in seconds. Recommendation: extend the bridge failure payload and
   the app's message for the statuses that carry meaning (404/409/429).

5. **A module-level `#[allow(dead_code)]` hides rot.** Removing it from `chat.rs` and `session.rs`
   revealed **16** dead items. `chat.rs`'s native markdown pipeline (the GTK renderer's text
   transforms) was deleted in this change (611 → 305 lines; 3 dead tests removed with it).
   `session.rs` still carries `allow(dead_code)` over six unused helpers (`folder_is_private`,
   `attach`/`prepend_history`, `first_run_marker_in`, `unsafe_saved_folder`, `unsafe_saved_jar`,
   `held_launch_rows*`); delete or test them next.

6. **The session jar is plaintext.** `~/.config/unofficial-muse-for-linux/account/cookies.txt`
   is mode-checked but unencrypted. This is a recorded, owner-level decision (keyring is not
   available to this seat), not a code defect — it stays on the list until the owner decides.

7. **Docs drift.** `architecture.md` still calls `apps/muse` a "Libadwaita shell"; the
   full-port baseline still describes the GTK window as the live surface. Rewrite both to the
   Tauri/React reality, and consider splitting `feature-parity.md` (191 KB) by area so a row can
   be edited without touching a megafile.

### S3 — hygiene

8. **Ten duplicate crates**, led by `base64` 0.22 (ureq) vs 0.23 (reqwest/hyper). One HTTP stack
   would remove it and shrink the dependency surface.
9. **Space preview opens exported HTML in the default browser** (`pages_preview.rs` writes a temp
   file and calls `launch_default_for_uri`). The content is service/space-authored; the app's own
   window would be the safer default.
10. **58 `thread::spawn` sites in `webui.rs`** — one per worker read. Fine at current rates, but
    there is no pool and no cap; a slow service plus a polling page can stack threads.
11. **Lock-poisoning handling is inconsistent**: some sites use `unwrap_or_else(|e| e.into_inner())`,
    others `if let Ok(..)`, which silently skips work. Pick one policy and state it.
12. **120 tests live inside `webui.rs`**, which is why the file is 9.8 K lines; they belong in
    `apps/muse/tests/` or a `webui/tests.rs`.

## Verification state at this commit

- Gates: `cargo fmt --check`, `cargo test --workspace` (320 bin + crate suites), clippy
  `-D warnings`, `tsc --noEmit`, 319 web tests, 275 Python tests — all green.
- Live: 22 pages wired and answering; signed-in reads for chat (32 rows), threads (14), tasks
  (34/25), library (250), feed (27), ideas (60), goals (54); connections supported, shared agents
  unsupported for this account; games host `unavailable`; transcript `none` (non-meeting chat);
  rail pages pressed over AT-SPI with live content.
- Unproven: cancel semantics (`cancelled:false` twice), a transcript from a real meeting,
  approval reads/decisions, dictation, folder-grant dispatch on this seat.

## Suggested order

1. A pin/route doctor + CI equality check (S1.2) — cheapest guard against the failure that hid
   behind "gateway request failed".
2. Carry adapter status into error sentences (S2.4).
3. Borrow-scope rule + `try_borrow` at handlers (S1.1 class).
4. Split `webui.rs` (S2.3) and move its tests out (S3.12).
5. Delete `session.rs`'s dead helpers and drop the module-level allow (S2.5).
6. Docs rewrite (S2.7), duplicate crates (S3.8), preview isolation (S3.9).

## Addressed since this evaluation

- **S1.2 (pin drift).** `scripts/adapter-pin-check.py` compares the installer's pin with an
  installed adapter, prints the route count and integrity manifest, and exits 1 on drift; CI runs
  it right after provisioning. It prints exactly the four lines that would have named this seat's
  stale 259-route install.
- **S2.4 (error flattening).** The bridge now carries the pinned client's HTTP status into
  `detail` (`HTTP 404`), for both raised gateway errors and refused bodies; the app already
  appends a detail to its fixed sentence, so the message reads "…failed. (HTTP 404)" instead of
  the same sentence for every cause. Tests cover the status, the non-numeric case, and the
  refused-body path.
- **S1.1 (borrow/panic class), contained.** `web_shell::serve` now runs the dispatcher inside
  `catch_unwind` and answers the page's own ticket with `internal error on that request` instead
  of letting a panic unwind through the GLib trampoline and abort the process (which is what the
  `RefCell` bug in `0bc68ca` did). A unit test proves a panicking call comes back as `Err`.
- **S2.5 (dead code), partly.** `chat.rs`'s renderer-era pipeline and its three tests are gone
  (611 → 305 lines). `session.rs`'s six unused helpers and its module-level `allow(dead_code)`
  remain the next cleanup.

