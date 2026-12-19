# Retiring the GTK renderer

The Linux client ships one surface: the React document in the Tauri shell window
(`apps/muse-window`). The GTK4/libadwaita window is retired — it is never
presented, `MUSE_SHELL=gtk` is refused by name, and a build with no window
binary exits instead of opening it. The renderer's code and its `gtk4`,
`webkit6` and `libadwaita` dependencies are gone.

This note records how the retirement was measured and carried out; the
intermediate counts, seam plan and port order below are historical.

## Done

| Commit | What |
|---|---|
| `bb7428d` | Fallbacks removed; native Wayland proven; AppRun's forced `GDK_BACKEND=x11` stripped, with a build-time guard |
| `058bb0a` | `settings_view.rs` — settings payload, policy/updater projections, voices |
| `b015bf5` | `listings_view.rs` — library rows/total, five confirm arms, space writes/reads |
| `9fd2936` | `page_state.rs` — chat rows/approvals/composer/model/turn views, status cache, threads, search, memory |
| `aa27df3` | `account_state.rs` — goals, ideas, local host, feed, tasks |
| `04572fb` | `surface_state.rs` — every remaining widget-free item moved out of `pages.rs` |
| `95dd9f6` | Last repaint hook (`refresh_history`) and its widget-context store deleted; guard test added |

The five `*_view` / `*_state` modules hold **~4,100 lines** of state and carry a
test that fails if any of them names `gtk4::` or `adw::`
(today `the_crate_names_no_gtk_type` in `main.rs` scans the whole crate).

`pages.rs` went from 17,574 to **9,653 lines of code** (plus a 3,900-line widget
test module that goes with the renderer).

Structural note for whoever deletes the tests: the `#[cfg(test)] pub(crate) mod
tests` block does **not** run to end of file — it ends at line 12,892 and 664
lines of real state (activity, connector detail and their stores) follow it.
Cutting from the `#[cfg(test)]` marker to EOF therefore deletes live code; cut
to the module's closing brace instead, and `chat_view.rs`'s one GTK test calls
`pages::tests::a_press_rewords_every_row_from_the_one_arm`, so it goes in the
same commit.

## The wall: `app::Chat`

`impl Chat` in `apps/muse/src/app.rs` is **one 4,244-line block, 129 methods**.
Only 15 methods contain literal `gtk4::`; the rest touch widgets indirectly
through fields (`transcript: ListBox`, `composer_row: ComposerRow`, `panel_*`
labels, `notice`, `model_combo`) — which is why no mechanical split is possible.

**Status after the surface work (20 of 36 seam pairs routed).** `Chat` no longer
holds the transcript, heading, model picker, any panel list or label, the
identity labels, the scrolled window, the mic handle or the panel toggle —
those are `ChatSurface` calls, and both impls exist (`chat_surface_gtk.rs`,
`headless_surface.rs`).

**What still ties `Chat` to widgets is now precisely three things, all inside
`app.rs`:**

1. `install(content: &gtk4::Box) -> Rc<Self>` assembles the window column from
   `chat.header`, `chat.notice`, `chat.delete`, `chat.scrolled`,
   `chat.composer_row.widget()` and `chat.panel`; it also calls `build()`.
2. `wire()` connects `composer_row`'s buttons/entry and `panel_toggle`'s
   signals to the logic.
3. Six panel/focus methods (`toggle_panel`, `face_panel`, `panel_widget`,
   `panel_holds_focus`, `focus_panel`) read `self.panel`/`self.panel_toggle`.

The last refactor is therefore: a `ChatWidgets` struct (`scrolled`, `header`,
`panel`, `composer_row`, `older_button`, `delete`, `notice`, `panel_toggle`),
`build`/`install` returning it alongside the chat, `wire` and the six methods
becoming free functions over `(&Rc<Chat>, &ChatWidgets)`, and only then
`Chat::new(surface)` + `Chat::headless()`. Deleting a field before that step
fails in `install()`, which is why the fields are still there.

The logic it holds is the app's primary path: send (composer → provider or
session), streaming deltas, stop, history/open/delete, model choice, approvals,
policy, local host, dictation. `webui`'s `WebRoutes` are closures over these
methods; `main.rs` builds the whole GTK window around them.

The indirect reach is measurable: **36 distinct (widget, method) pairs** —
`composer_row.refresh` ×18, `composer_row.set_input_text` ×5, `set_label`,
`set_text`, `set_visible`, `append`/`remove` on the panel lists, `grab_focus`,
`connect_changed`, and `self.panel`/`self.transcript` passed by value. That
list is the trait's whole surface, and it is why a `ChatSurface` trait (GTK
impl for now, cache-writing impl for the headless host) is cheaper than porting
the methods by hand: the 4,244 lines of logic stay put while the 36 seams
become one indirection.

## Deletion inventory (measured at `dabf68b`)

The port order deletes code only after `main.rs` stops building the GTK window,
but nothing recorded which modules the Tauri launch still constructs. It
constructs nearly all of them: `build_ui_now` runs in the Tauri mode too -- it
skips `window.present()`, not `show_main` -- so `show_startup_surface` →
`show_main` → `app::Chat::install` → `GtkSurface` executes on every signed-in
launch. A module is only deletable here when nothing in that assembly names it.

| Module | Lines | Live inbound callers (non-test) | Tauri path? | Action |
|---|---|---|---|---|
| `pages.rs` | 13,582 (3,246 in its `#[cfg(test)]` block, 671 live lines after it) | `webui.rs` 356 refs (today's held-state reads), `app.rs` 86, `main.rs` 44, `web_signin.rs` 5, `web_shell.rs` 4 | yes -- `webui` imports the `Held*` types `pages` re-exports | keep |
| `widget.rs` | 636 | `pages.rs` 27 (frames), `main.rs` 9 (probe, staging), `webui.rs` 3 (`widget_available`, `helpers_expected`), `account_state.rs` 1 | yes (`webui.rs:38`, `:1559`) | keep |
| `chat_view.rs` | 798 | `chat_surface_gtk.rs:222,233,240,241` (`populate`, `set_newest_text`, `pending_row`, `PENDING_WIDGET`), `app.rs:4625` (`pending_child`) | no caller in `web_shell`/`webui`; reached only through `Chat::install` | **blocked** |
| `composer.rs` | 1,013 | `chat_surface.rs:10,33` (the trait's `Composer`/`ReplyQuote`/`StagedImage`), `chat_surface_gtk.rs`, `headless_surface.rs`, `app.rs` 9 | yes -- the trait's signatures are the composer's pure state | **blocked** |
| `signin.rs` | 431 | `main.rs:1273` (`SignIn::build` in `show_signin`, `!tauri` only), `web_signin.rs:56` (`validate_link`) | half -- `validate_link` is live, the form is not | **blocked** |
| `settings_view.rs` | 356 | `account_state.rs:319` glob re-export → `pages.rs` → `webui.rs:30` (`HeldSettings`) | yes | keep (GTK-free state) |
| `web_signin.rs` | 240 | `main.rs:1199` (`signin_in_shell`), `:1253` (`show_signin`), `webui.rs` 4 | yes | keep |
| `pages.rs` tests | 9,666–12,911 | `pages.rs` only; `chat_view.rs:728` calls `pages::tests::a_press_rewords_every_row_from_the_one_arm` | tests only | **blocked** |
| `dashboard.rs` | — | does not exist, and `git log --all -- '*dashboard*'` finds no such file ever | — | n/a |

What blocks each removal, verified by taking the `mod` line out and compiling:

- `chat_view.rs` — its only production painter is `GtkSurface::render_rows`,
  `rewrite_newest` and `pending`; with the module gone the surface
  `Chat::install` builds paints no transcript. Deleting it means moving those
  builders into `chat_surface_gtk.rs`, not deleting them.
- `composer.rs` — one file holds both the GTK row and the pure `Composer` /
  `Dispatch` / `StagedImage` state that `ChatSurface` and `Chat` name in their
  signatures. Only the row can leave, and only once the trait stops taking a
  `Composer`.
- `signin.rs` — `validate_link` is called by `web_signin.rs` on the Tauri path,
  so the module stays; the `SignIn` form's only call site is `show_signin` in
  `main.rs`, the no-WebView fallback, which this slice may not touch.
- `pages.rs` tests — the block does not run to EOF (671 lines of live state
  follow it), and `chat_view.rs`'s one test calls into it, so it cannot go
  before `chat_view.rs` does.

So no module qualifies at this commit; the first available deletion stays the
one the port order names — `chat_view.rs` together with `chat_surface_gtk.rs`
after step 5 — and it is gated on the `main.rs` port, not on a missing seam.

## Port order

1. **Dependencies.** Add `glib`/`gio` as direct deps (GLib, not GTK UI). They are
   already in the lock as `gtk4`'s transitive deps, so the Flatpak vendor tree
   already carries them; only `Cargo.toml`/`Cargo.lock` change.
2. **`core.rs`: `Core` replaces `Chat`.** Keep the fields that are state —
   `session`, `client`, `live_tx`, `provider_turn`, `thread`, `composer`
   (`composer::Composer` is pure; only `ComposerRow` is GTK), `recording`,
   `armed_delete`, `local_host`, `send_note`. Delete the widget fields.
3. **Replace each widget seam with the state that already exists.** The React
   page reads these, so the headless host writes the same things the painter
   wrote:
   | Widget seam | Replacement |
   |---|---|
   | `self.render()` | `self.cache_web_chat()` (`HeldChat` → `chat_cache`) |
   | `self.composer_row.refresh(..)` | `composer_cache(ComposerView)` (`page_state`) |
   | `self.composer_row.set_input_text(..)` | `composer.set_text(..)` then `composer_cache` |
   | `self.paint_chips()/paint_reply()/paint_pending()` | no-op; the page reads `ComposerView`/`HeldChat` |
   | `self.say_send_note(..)` | store the note, then `composer_cache` |
   | `self.paint_approvals/decisions/policy/panel(..)` | the `*_cache` fns already called beside them |
   | `self.transcript` / `self.panel_*` appends | drop; rows travel in `HeldChat` |
   | `gtk4::glib::timeout_add_local` / `idle_add_local_once` | `glib::timeout_add_local` / `glib::idle_add_local_once` (same types) |
   | `self.composer_row.input.clipboard()` | refuse; the page's paste path is `attach_blob` |
4. **Port the 45 route methods** onto `Core`, keeping sentences byte-identical.
   `web_send`/`send_text`/`send_via_provider`/`start_live` are the meat; the rest
   are short dispatches.
5. **`main.rs` on a plain GLib loop.** `gio::Application` (single instance +
   activation, no GTK), build `Core`, `web_shell::install(client, routes)`,
   `web_shell::launch`, updater/scheduler beats on the loop. Delete
   `build_ui*`, `show_main`, `show_signin`, `signin_in_shell`, `show_first_run`.
6. **Delete, one commit each:** `pages.rs`, `app.rs`, `chat_view.rs`,
   `composer.rs`'s row (keep `Composer`/`Dispatch`/`StagedImage`), `signin.rs`,
   `widget.rs`, `fixture.rs`, `window_state.rs`, `desktop.rs`'s GTK parts.
   Then `gtk4`/`libadwaita` leave `Cargo.toml`.
7. **Packaging.** `scripts/build-appimage.sh`: stop deploying GTK4/WebKitGTK 6.0
   (the `patch-webkit-path.py` stage, the 6.0 helper rpaths, the icon resource
   built with `glib-compile-resources` under GTK4); `flatpak/` manifest modules
   for GTK4/libadwaita go too. Re-measure the artifact — the bundle should lose
   tens of MB.

## Verification

- Per commit: `cargo fmt --all`, `clippy -p muse --all-targets --locked -- -D
  warnings`, `cargo test -p muse --bin muse --locked`, and the web suite in
  `apps/muse/ui` when the document changes.
- The whole-workspace suite includes GTK widget tests and exceeds a 10-minute
  terminal budget; run the bin target and say the full suite was not re-run.
- Before deleting `app.rs`, prove the headless host on a real seat: launch on
  Wayland with no `DISPLAY`, read history, open a thread, and send **one**
  message to a scratch thread, then confirm the row and the reply land in
  `chat.snapshot`. That send is the only step that cannot be done unattended.
- After the AppImage rebuild: launch with `env -u DISPLAY`, confirm the window
  paints, `xlsclients` stays empty, and the bundle size dropped.

## Done: the dead items behind the allow

The crate-level `#![allow(dead_code)]` and the code it covered are gone, and
with them `gtk4`, `webkit6` and `libadwaita` leave `apps/muse/Cargo.toml` and
`Cargo.lock`.

- The renderer's projections, fixture builders and window-opening helpers were
  deleted (179 items at the compiler's count). The pieces a surviving test
  module reads -- the WebUI document builders, the window-state file format,
  the composer's send gate, the space write/read records -- sit behind
  `#[cfg(test)]` instead, so the binary carries none of them.
- `gtk4::glib` call sites (`desktop.rs`, `scheduler.rs`, `web_signin.rs`,
  `web_shell.rs`, `main.rs`) now name `glib::` directly; `gtk4::gio` became
  `gio::`.
- `widget.rs` keeps one job: the staged-WebKit helper probe that decides
  whether a feed graphic may mount. Its frame builder went with the renderer.
- `pages_preview.rs` (the `space.preview` answer) writes the exported HTML to a
  temporary file and hands it to the seat's default handler; the app process
  builds no window, and the old GTK window would have needed `gtk::init`.
- `window_state.rs` keeps only the file-format contract its tests pin, behind
  `#[cfg(test)]`; the shell window owns reading and writing the file.

## What covers the deleted widget tests

Deleting the GTK renderer deleted 55 running and 6 `#[ignore]` widget tests
(365 -> 305 in the `muse` bin). That coverage did not move to prose: each of its
jobs now belongs to a suite that still runs.

| The widget tests checked | Where that is checked now |
|---|---|
| Transcript rows, day separators, pending and notice rows paint in order | `apps/muse/ui/src/Chat.test.tsx` (row rendering, day rows, pending turn, approvals) |
| A press rewords every row from the one arm; a refusal shows as an answer | `Chat.test.tsx` refusal/answer cases; `Feed.test.tsx` unit-detail refusals |
| Scroll follows the newest row only while the reader is at the bottom | `Chat.test.tsx` scroll cases; the shell keeps `follow` state in `Chat.tsx` |
| The composer's chips, reply bar and mic states | `Chat.test.tsx`; `Chat` state transitions are unit-tested headlessly in `app.rs` |
| Settings voice list, model picker, quick-chat entry | `Settings.test.tsx`, `QuickChat.test.tsx` |
| Feed graphics are sanitized before they mount | `Feed.test.tsx` (script/event-handler stripping, script-URL neutralization) — replaced the Python source assertion that read the deleted builder |
| A conversation renders and drives state with no widgets at all | `app.rs::headless_chat_renders_without_gtk` |

The suites that stand behind that table: 305 `muse` bin tests (headless state,
protocol, storage, routing), 315 React assertions across 27 test files, and 261
Python bridge/host tests. The `xvfb` GUI step left the workflow with them: it
ran zero tests once the widget tests were gone, and a gate that cannot fail is
worse than no gate.

