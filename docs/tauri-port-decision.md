# Porting the client to Rust + Tauri + React: analysis and staging plan

**Historical note:** This page records the planning decision from November 2026. The Tauri 2 shell window is now the app's only window; the GTK 4 renderer and its code are gone, and the AppImage ships only GTK 3 + WebKitGTK 4.1. Statements below about a GTK 4 state layer, bundled WebKitGTK 6.0, or a GTK fallback describe the old plan. See [GTK retirement](gtk-retirement.md).

**Status: S0 shipped, S1 gate met, S2 seven pages, S3 slices landed (Nov 21, 2026; its paste and
  decide presses were checked live the same evening), S4's window opens as the app's window and
  owns the account lifecycle -- a fresh clone signs in there, sign-out returns it to sign-in, and
  every page is reachable from its drawer (Nov 23, 2026).** The decision was made to continue
toward the Tauri/React end state. Stage S0 (the palette lift) is in the tree; S1's reference page —
Library, read-only, in the existing WebKitGTK view with real rows — is implemented and verified on
this seat; S2 has its first page, Goals, on the same contract. Everything below the stage list is
the analysis that produced the plan.

_Nov 20, 2026. Evidence: the inventory below is read from this tree at `3e652e1`; the Kyth Hub
comparison is read from `kyth/src/kyth-hub-web` (Tauri 2.11, React 18, `gtk 0.18.2` /
`webkit2gtk 2.0.2`); the Tauri engine facts are from Tauri's own docs and lockfile, not from a
build of this app under Tauri._

## The question

Kyth Hub looks better than this client, and it is a Tauri/React app. Should Muse follow it?

The comparison misfires in one specific way: **the Hub's polish comes from its stylesheet, not
from Tauri's engine or from React.** Its look is a 2,068-line `theme.css` with 59 design tokens
(layered navy surfaces, one blue→cyan accent ramp, a three-step text scale, a 12/14/20/999 px
radius scale, one card shadow and one accent glow), applied through class names. The React
components are thin: `HeroCard.tsx` is 61 lines with 8 `className`s and 6 inline styles;
`GaugeCard.tsx` is 81. Nothing about the framework produces that appearance, and the Hub runs on
the *older* Linux stack (GTK 3 + WebKitGTK 4.1).

So the real split is: **port to get flexbox/grid layout and browser devtools** (a developer-speed
argument, not a looks argument), versus **lift the design language into the existing client**
(a looks argument, days not months). This page prices the first and stages both.

## What a port keeps (the cheap half)

The Rust core is already UI-free and would move without changes:

| Stays | Why it is portable |
|---|---|
| `crates/muse-account` | Typed adapter over the Python bridge; no GTK |
| `crates/muse-local-tools` | Broker, grants, approval protocol, policy store; pure Rust + `serde_json` |
| `crates/muse-local-link` | Local-host transport and manifest |
| `crates/muse-tasks`, `crates/muse-reminder-runner` | Durable reminder store + headless runner |
| `crates/muse-calendar`, `crates/muse-mail`, `crates/muse-desktop` | Provider/portal connectors, UI-agnostic |
| `scripts/muse_account_bridge.py`, `muse_account_login.py`, `muse_account_host.py`, `muse_local_host.py` | CLI/stdio sidecars |
| `scripts/test-account.sh`, Python suites | Their subject does not change |
| systemd unit, Flatpak manifest, container AppImage recipe | Mechanical adaptation only |

Of the last 120 commits before this analysis, 29 touched nothing but this core.

## What a port rewrites

`apps/muse` is 14,555 lines; **~11,700 of them are widget construction.**

| File | Lines | Becomes |
|---|---|---|
| `pages.rs` | 6,192 | ~10 React route components (Library, Ideas, Goals, Feed, Search, Create, Account, Local host, Policy, schedule lists) |
| `app.rs` | 2,483 | Shell: rail, side panel, page stack, window sizing, session state |
| `composer.rs` | 616 | Composer card, attachments, send/stop, keyboard handling |
| `chat_view.rs` | 588 | Transcript rows, streaming text, working bubble, option pills |
| `chat.rs` | 539 | Chat page state and navigation |
| `widget.rs` | 334 | Feed widget frames — becomes DOM/`<iframe>`, a simplification |
| `local_host.rs` | 952 | Controller logic stays; cards, grants and log rendering do not |
| `theme.css` | 298 | The look's **spec**; becomes a web stylesheet (Hub's is 2,068 lines, so expect 1.5–2k) |
| other (`main`, `session`, `update`, `login`, `signin`, `voice`, `images`) | ~1,100 | Split: pure logic moves, rendering is rebuilt |

Widget surface to re-express: 183 `Label`, 149 `Box`, 117 `Button`, 51 `ListBox`, 32 `ListBoxRow`,
28 `Window`, 23 `Entry`, 10 `ScrolledWindow`, 9 `CheckButton`, 6 `Popover`, 5 `Stack`, 3
`adw::OverlaySplitView`, plus `Paned`, `FlowBox`, `ComboBoxText`, `TextView`.

**Tests: 98 in-app assertions** (30 in `pages.rs`) drive real GTK widgets. They cannot be
translated; they get re-expressed as DOM tests. Expect a window where layout and interaction
regressions slip past the new net, because the old tests assert what GTK produced.

## Integrations that must be re-homed

Each is GTK- or process-bound today:

| Today | Line | Under Tauri |
|---|---|---|
| `gtk4::FileChooserNative` for folder grants | `pages.rs:728` | Portal dialog (`rfd`/`ashpd`); portal permissions on KDE differ |
| Self-update: download AppImage, verify, swap, relaunch | `update.rs` (388 lines) | Keep as a Rust command, or `tauri-plugin-updater` and lose the relaunch-as-new-instance logic |
| Single instance via Gio application flags | `main.rs:82` | `tauri-plugin-single-instance` |
| `glib::timeout_add_local` pumps in nine modules | app-wide | Events pushed from Rust, or timers; every timing-sensitive behaviour (stream coalescing, page-fill retries, approval expiry) must be re-proven |
| `webkit6::WebView` feed frames with helper staging | `widget.rs` | `<iframe>`; the `/tmp/.webkitgtk-6.0-umfl` staging disappears |
| Image fetch + disk cache | `images.rs` (150) | `#[tauri::command]`, mostly copy-paste |
| Voice: spawn external command | `voice.rs` (194) | Same, as a command |
| Sign-in: spawn Chromium | `signin.rs` (307) | Same |
| AT-SPI names already added to GTK widgets | app-wide | ARIA in the DOM; WebKitGTK's a11y tree is weaker than GTK's |

## Keeping today's look and feel

| Property | Cost |
|---|---|
| Colors, radii, type sizes, shadows, spacing, gradients | Transliterate directly; `theme.css` is the spec |
| Chat shapes (bubbles, floating composer, pills) | Direct |
| Keyboard navigation, focus order, list traversal | Rebuilt by hand; GTK gives these free |
| Text selection, IME, context menus, drag-and-drop | Rebuilt or subtly different |
| Native folder dialog, window decorations, system theme following | Replaced by portal/web equivalents |
| Scroll physics and scrollbar behaviour | Engine-specific; will not match |
| Pixel identity | **Not achievable** — the engine changes (see below) even if the CSS is identical |

"Same look and feel" therefore means same design language and same interaction contract, not same
pixels. The seam that exists today (libadwaita defaults under KDE/Breeze) disappears in one
direction: a web UI looks identical on every desktop, which is part of why the Hub reads as
polished on the same machine.

## Engine reality

- **Tauri 2 on Linux is GTK 3 + WebKitGTK 4.1.** `tauri 2.12.6` depends on `gtk 0.18 (v3_24)` and
  `webkit2gtk 2`; the Hub's own lockfile agrees (`gtk 0.18.2`, `webkit2gtk 2.0.2`), and KythOS
  ships `webkit2gtk4.1` to match.
- The **GTK4 / WebKitGTK 6.0 migration is merged on Tauri's `dev` branch** (tauri#14684) but rides
  Tauri 3, a draft milestone; it is a breaking change and not a released target.
- This client bundles **WebKitGTK 6.0** today (Feed widgets, Library previews). A Tauri 2 port
  therefore either ships a second WebKit generation or forces those views down to 4.1.
- Known Linux webview failure modes hit NVIDIA/Wayland first (blank window, `AcceleratedSurfaceDMABuf`,
  Wayland `Error 71`), which is the seat and the "native Wayland, not XWayland" gate this project
  still owes.

## Effort

Order-of-magnitude, one experienced developer familiar with this code:

| Phase | Estimate |
|---|---|
| Tauri shell, window, routing, state/IPC plumbing | 1–1.5 weeks |
| Read-only and settings pages (Library, Ideas, Goals, Feed, Search, Create, Tasks, Policy, Account, Local host) | 3–4 weeks |
| Chat: transcript, streaming, composer, attachments, side panel | 2–3 weeks (hardest, most bespoke) |
| Integration re-home (chooser, update, instance, images, voice, sign-in, widgets) | 1 week |
| DOM tests, a11y, packaging rework, Wayland gate | 2 weeks |
| **Total, before the parity-bug tail** | **~9–11 weeks** |

Risks, in order: (1) regressions in the newest, least-exercised surfaces — streaming transcript,
approval cards, local-host console; (2) losing the GTK widget tests that currently encode layout
guarantees; (3) a second WebKit in the bundle and a lower glibc baseline if Tauri 2's 4.1 is
adopted; (4) the P9 accessibility gate getting harder, not easier.

## Staging plan

Each stage is independently useful and leaves the app shippable. Stop at any gate that disappoints.

- **S0 — Lift the design language (days). SHIPPED Nov 20, 2026.** Kyth Hub's token set is in
  `apps/muse/src/theme.css` as `@define-color` (`hub_ground`, three surfaces, hairline pair, the
  `#36a3ff → #55e5c1` ramp, three-step ink, status colors) and styles the rail, the page sidebar and
  the chat shell; pages keep following the system theme. Gate met: Patrick reviewed it on his seat
  and asked for the glows removed, which is in. No architecture change, no lost tests.
- **S1 — Reference page in HTML (1–2 weeks). STARTED Nov 20, 2026.** Library is the reference page:
  `apps/muse/src/webui.rs` renders it in a `webkit6` view inside its own window. The page is a React
  18 + TypeScript app under `apps/muse/ui` (Vite build, then `scripts/inline.mjs` folds CSS and JS
  into one `built/app.html`, `include_str!`ed — no dev server, bundler or second engine at
  runtime, and the built file is committed so a plain `cargo build` needs no Node).
  Data comes in as a boot payload inlined into the document, so the page paints from what the native
  page last read; `library.snapshot` then reads through `library_snapshot()`.
  **The JS→Rust command channel is built for this page** and is the pattern the rest will copy:
  a `UserContentManager` message handler named `muse` takes `{"id","cmd"}` and answers through
  `window.museReply(id, reply)`; every command is logged with its name. Commands read native state
  only, and a mutating command arrives with the first page that mutates.
  Two findings from the first run, both fixed in the same slice: WebKit's accelerated surface paints
  nothing capturable on a seat without working GL (the page forces
  `HardwareAccelerationPolicy::Never`, which is also the right default for a static local page), and
  a load-finished probe (`JSON.stringify({cards, rows, boot, err, text})` to stderr) is what
  distinguishes a blank document from an empty one.
  Three fixes from comparing the two pages on the same data: the web view's entry point now starts
  insensitive and is enabled only once a listing lands, so the page cannot open claiming the library
  is empty while the native fill is still in flight (a slow listing here took 27 s); the header
  reads the service's own `total_count` ("50 of 127 items") instead of the page count; and the fill
  keeps that total beside the rows for the channel to read.
  Refresh is honest about its name: `library.snapshot` answers a page open from the held rows, and
  `library.refresh` reads the service on a worker thread and answers when that listing lands (a
  listing has taken 27 s here, so the page allows 120 s for it and shows "Refreshing…"). A refusal
  or a timeout reaches the page as a failure banner, never as an empty library.
  S1's gate is met for this page: 50 cards rendered from 50 rows, a snapshot on open, a wire read on
  Refresh, no JS error, side by side with the native page on the same data -- and a DOM suite of six
  tests (`apps/muse/ui/src/Library.test.tsx`, vitest + jsdom) that checks the boot rows and total,
  the not-loaded state, the wire refresh, a refused refresh, tab+search filtering, and an empty
  filter result. The `Web UI` CI job runs them and fails if the committed `built/app.html`
  differs from a fresh build.
- **S2 — Page migration (2–3 weeks). COMPLETE: Local host is the ninth page (Nov 21, 2026).**
  Remaining read-only and settings pages, one at a time, behind the same GTK shell. Goals copies
  S1's contract: `open_goals_window` renders a boot payload of the roster and the Tracking section
  the native fill last held; `goals.snapshot` answers from those held rows, `goals.refresh` reads
  both listings from the service on one worker thread and updates the cache. A Tracking read that
  fails travels as `tracking_error` with the roster, so the page never reports an unread section as
  an empty one. The page mirrors the native roster: one screenful of Tracking with an in-place
  "Show more", category filters built only from categories in hand, group headers where the group
  changes, the service's completion state on a disabled box, and the same 240-character body
  clamp. Two changes came with it: the reply wait is a 100 ms timer instead of an idle handler
  (an idle poll spins a core for the whole of a slow listing), and the bundle is now shared by both
  pages (`built/app.html`, the boot payload names the page), so S3's pages need no second artifact.
  Tasks is the third page, and the first whose sections are not all one listing: `tasks.snapshot`
  answers the schedules and runs the native fill held plus a re-read of the local reminder store
  (local state, so no wire trip), and `tasks.refresh` reads the service on a worker thread and
  merges the local rows back in on the main loop. Rows carry the native page's own labels
  (`schedule_label`, `run_label`, `reminder_row_text`), so date and status wording cannot drift
  between renderers, and a `loaded` flag separates an account with no schedules from a page that
  has not read them — a distinction an empty list alone cannot make. The Goals slice also got a
  correction: a failed Tracking read used to clear the web cache's rows; it now keeps the rows the
  native page still shows, in the cache and in the reply, and reports the failure beside them.
  Ideas is the fourth page and the first that shares its row code: `ideas.snapshot` and
  `ideas.refresh` follow the same contract, and the roster's group order and body clamp live in
  one `apps/muse/ui/src/listing.ts` used by both Ideas and Goals, so the two cannot drift. Its rows
  carry the service's own icon (the native default when none), and `loaded` again separates an
  empty account from an unread page. The host-side GUI helpers this migration needs for visual
  checks -- screen capture of one window, a click, window close/raise/unminimise, and a launcher
  that waits for a viewable window -- now live in `scripts/x11-shot.py`, `scripts/x11-click.py`,
  `scripts/x11-window.py` and `scripts/muse-gui.sh` instead of a temp directory. That launcher
  returns the app's own window -- the shell window -- and nothing else (Dec 2, 2026): it has no
  flag for the native window and it clears `MUSE_SHELL` before starting, so an inherited value
  cannot pull a launch back to GTK. It used to force `MUSE_SHELL=gtk` so its driver had a widget
  tree to walk, and the cost was exactly the gap this page records: the composer's model picker
  was missing from the React page while every check made through the launcher "passed" against
  the native window. The `--gtk` flag is gone, and so is the Settings script that launched the
  native page, for that same reason.
  Threads is the fifth page and the first whose row wording is projected natively rather than
  queried per field: `fill_threads` already computes each row's day group, snippet-and-clock meta
  line, pin order and side-chat split with the helpers the native list uses, so the cache is
  filled by that same paint (`held_threads_from`) and the page cannot word a row differently from
  the list beside it. `threads.snapshot` answers from those rows; `threads.refresh` re-reads the
  account listing -- the expensive connect read, which is why it leaves the main loop -- and the
  reply and cache update together. The page keeps the native shape: pinned rows above the day
  groups, one header per group, unread badges from the listing's own count, side chats under their
  own header, and `loaded` again separating "no conversations" from "not read yet". Seven DOM
  tests (`Threads.test.tsx`) cover the groups, the unread and meta line, both empty states, a wire
  refresh, a refused refresh and a failed read beside held rows.
  Feed is the sixth page, and the first with service-supplied graphics. The native card's
  attachment renders in a locked-down WebKit view (scripts on, navigation ignored, links handed to
  the system browser). The web slice first tried the same shape as an `<iframe srcdoc>` with
  `sandbox="allow-scripts"`; on this build's WebKitGTK the frame never painted — the probe found
  the attribute set and the frame's document empty — and a sandboxed `data:` URL frame came back
  empty too, so the page fell back to plain DOM: each graphic is inserted into its own **shadow
  root**, which keeps the service's `<style>` inside the widget, never executes its `<script>`
  (`innerHTML` does not run scripts), and lets a card-sized element grow to the graphic's natural
  height. A click guard cancels presses on links, so a graphic cannot navigate the window away;
  links inside a graphic are therefore inert here, where the native frame hands them to the
  desktop, because the page has no channel to launch one. A graphic renders live only on the first
  two graphical cards (`widget_available` on this host), the rest keep the service's extracted
  text, exactly as the native paint decides. Heroes are the
  other new shape: a document loaded from `about:blank` cannot read the cache's `file://` images,
  and inlining 34 heroes in the boot payload would carry megabytes, so `feed.hero` answers a
  cached image as a base64 data URI, fetched per card only when the card asks, and cache-only —
  the native fill owns the download. Card wording is projected natively again: `held_feed_from`
  reuses `feed_meta_line`, `relative_time`, `feed_row_cta` and `feed_body_markup` (so the body's
  links arrive resolved, as the GTK label's markup has them), and `fill_feed` fills the cache on
  both the cached and the fresh path, enabling the page's button only once a listing exists. Ten
  DOM tests (`Feed.test.tsx`) cover the prompt and status, the card order and native wording, the
  shadow-root graphic and its fallback text, the body's link markup, the hero data URI, both empty
  states, a wire refresh, a refused refresh and a failed read beside held cards. A card's service
  action reads as a label, not a button: the slice cannot run the action, so it cannot offer a
  control that does nothing. `feed.hero` is cache-only by construction — it goes through
  `fetch_hero_cached`, which refuses every non-http(s) address (a `file:` path can never be read)
  and only calls `is_file()`, so a page open issues no download; the download stays with the
  native fill (`fetch_hero`) — and the lookup and the read now run on a worker thread
  (`Answer::Later`), so a card asking for its hero never puts file I/O on the UI thread.
  The native frame got the same correction the web slice needed: `widget::document` paints a light
  shell (`#ffffff` ground, `#14161a` text, `color-scheme: light`), because the service authors its
  widgets for a white page and their near-black text disappeared into the old `#1e1e1e` shell. Two
  more native faults came out of that check: the frame's measured height was applied with
  `set_min/max_content_height`, which a `Never`-policy scroller ignores for its own allocation (the
  frame laid out at zero and painted nothing), so the fit now sets an explicit `set_size_request`
  and the cage carries a white ground; and a load failure now names its URI and error in the log
  instead of collapsing to a silent blank.
  Search is the seventh page, and the first whose native side is a query rather than a listing. It
  keeps the contract and adds the read that page needs: `search.snapshot` answers the query and rows
  the native search last painted (a boot payload carries both, so the page shows what was searched,
  not just what came back), and `search.run` takes the reader's own words in the request, runs the
  account read on a worker thread and updates the cache the native page shares. An empty query is
  refused without a read, exactly as the native page refuses it, and a failed read reports beside
  whatever rows are held. Rows carry the conversation id the native row uses to open Chat and are
  dropped without one, exactly as the native paint drops them, so the two lists cannot disagree.
  A row is a press in both windows (Nov 23, 2026): the page hands the row's conversation id to the
  shell's own `openThread`, which is the drawer's `history.open` switch, so a search result opens
  the chat it belongs to instead of sitting there as text. Because the page
  can read on its own, its Web view button is live from the start rather than waiting for a native
  fill; the page says plainly when no search has run yet. Eight DOM tests (`Search.test.tsx`) cover
  the held query and rows, the not-run state, a search carrying its words, the empty query, a
  refused read, a failed native read, the no-matches sentence, and the sentence for matches the
  service counted but this build could not map to rows, plus the press that opens a result's
  conversation and the unpressable row a standalone page renders. That last sentence was the live
  bug until Nov 23, 2026: every query answered a count (6, then 20) and zero rows. The recorded
  answer shape (below) is what fixed it; the page's wording stays as the guard for a shape this
  build does not recognise.
  **The search answer's shape is recorded now (Nov 23, 2026).** A live probe logged the key names
  only: `{"has_more": bool, "hits": [{chat_event, session, snippet}]}`, where `session` carries
  `session_id`, `title`, `pinned`, `archived`, `is_thread` and `chat_event` carries `session_id`,
  `display_text`, `role`, `seq`, `occurred_at_ms`, `message_id` and friends. No hit has a
  top-level id, which is exactly why the bridge's alias hunt found none and everything was
  dropped. `search_rows` now flattens each hit into the conversation it belongs to (the session's
  id, so the row opens it), titled by the session and lined with the matched snippet; a hit with
  no session anywhere is counted and not listed, and any other answer shape still goes through the
  tolerant container hunt. Seen live in the shell window: one press of the page's Search for
  "Rowyn" answered 20 results, each with its conversation title and snippet, and pressing the
  first row switched the window to Chat on that conversation (`history.open answered`, the drawer
  row marked). The bridge's own tests pin the recorded shape, the orphan hit and the legacy
  container path (`scripts/tests/test_account_bridge.py`). The live check also
  needed a way to type: `scripts/x11-type.py` joins the other host-side helpers (XTEST keys,
  `--clear` for select-all first), since this host has no xdotool.
  Settings is the eighth page, and the first whose native side is held state rather than a listing.
  `settings.snapshot` answers the saved link's interpreter and session folder (read fresh -- one
  small file), the updater's last answer (cached by `paint_updates`, so the page and the Updates
  section cannot tell different stories), and the policy the chat panel last painted, cached by
  `paint_policy` through the panel's own flip table -- so the only rows the page names a flip for
  are the rows a press there would flip. It adds no wire read and no write: the three presses that
  change anything (check, download, restart) and Sign out stay on the native page, and the page
  says so in words rather than offering a control that does nothing, the same rule the Feed card's
  action follows. `link` carries paths only; the session jar never reaches a page. An unlinked
  clone reads as "no saved link" rather than a failure, and an unread policy travels as
  `loaded: false` with the panel's own note ("Link your account first."), so an empty section is
  never mistaken for an empty service. A Settings visit asks the chat controller for the policy
  read when the cache is still empty -- otherwise the page would sit on "not read yet" until
  someone opened Chat, which the live check found on a fresh launch. That answer is pushed rather
  than polled for: `settings_policy_cache` reports whether the projection actually changed,
  `paint_policy` calls `webui::settings_policy_changed()` when it did, and that evaluates
  `window.musePolicyReady && window.musePolicyReady();` in the Settings window, whose page re-asks
  `settings.snapshot`. The window registry holds one weak reference per page, so a closed window
  needs no cleanup and a page without an open window is simply not nudged; a repaint that paints
  the same policy nudges nobody. The page's four-retry timer is gone: an unread policy is a state
  to show, not a reason to guess how long a read will take, and a policy that changes while the
  window is open now reaches it the same way. Ten DOM tests (`Settings.test.tsx`) cover the held
  link and rows, the app's nudge filling an unread policy (with exactly one read on open, so a
  poll would fail the test), the hook being removed when the window closes, a policy read's
  failure note, the staged-update sentence, the updater's own status, the unlinked clone, and a
  refused snapshot. The push was seen live on this seat: a throwaway startup hook opened the page
  while the chat panel's read was still in flight (`policy.loaded=false`), and the Policy section
  then filled with the service's 14 rows -- two flippable, the protocol table, the heading entry --
  with no timer in the page to do it. The live check on this
  seat rendered the service's 14 policy rows (two flippable, the protocol table, the heading entry
  it publishes as a row), both link paths and the checkout update line, with no WebKit console
  errors and no window-level faults.
  Local host is the ninth page, the last of S2's read-only set, and the one whose native side
  already owned a read model: `localhost.snapshot` answers the host controller's own
  `HostSnapshot` -- phase, notice, device id, granted folders, pending cards and the activity log
  -- projected by `held_localhost_from` and re-projected on every native paint. The host polls
  itself every 250 ms and each repaint lands in that cache, so the page follows the pump by
  re-asking its own snapshot: a cache read, not a wire trip, and the reason a card's countdown
  stays honest (the native side recomputes it per paint). A grant's line is `grant_row_text`'s
  wording, a card's body is `preview_content`'s clamp, the deadline is `approval_countdown`'s
  sentence, and the log is newest-first as the native list paints it, so the two renderers cannot
  describe one grant two ways. Nothing here decides anything: granting a folder, start, stop and
  revoke, Allow once, Deny, Clear log and the saved allow-writes policy all stay on the native
  page, and the card says where the decision lives rather than drawing a press that would bypass
  the one-time approval the boundary exists for. The snapshot's card array is named `pending`
  rather than `cards` because the boot payload names the page by shape and `cards` is Feed's key:
  the compiler refused a Feed boot that carried a Local host state, which is the argument for
  one distinct key per page. Six DOM tests (`LocalHost.test.tsx`) cover the held read model, the
  three empty states, a card's exact path and content with no press offered, a move's destination
  and the deciding state, a card that arrives on a later pump, and a refused snapshot; a Rust test
  pins the projection's borrowed wording and the log order. The page was rendered in the preview
  browser with a stand-in channel answering its own read from the boot payload, which caught one
  fault: the controller's ordinary status line was drawn in the error banner, and it is now a
  neutral line beside the phase, with the pink banner kept for a refused read. The live check on
  this seat then opened the real window: a startup hook (a throwaway patch, reverted before the
  commit) showed the native Local host page and opened its Web view, and "Local host · web view"
  (1040x760) painted from the host's held state -- the phase badge "not running", the controller's
  own "Disconnected. No folders shared with Muse." line, and the three empty sections -- with the
  probe reading the page's DOM back as
  `{"grants":0,"cards":0,"log":0,"phase":"not running","device":""}` after one
  `localhost.snapshot` over the channel. The native page beside it carried the same notice and the
  same empty lists, so the two agree on what an idle host looks like. The press itself is the one
  thing this seat would not give: injected input has stopped arriving here (under Xwayland
  `XTestFakeMotionEvent` and key events are ignored, and `XWarpPointer` moves only Xwayland's own
  pointer, so presses land wherever the compositor's pointer sits -- confirmed by a KWin script
  that activated the window and reported it active), so the hook made the two calls the button
  makes rather than a click making them.
  Gate: every page's behaviour has a DOM test that replaces the GTK assertion.
  Every page now reads for itself when the shell is the only surface (Nov 23, 2026). The contracts
  above answer from the held rows, and those rows are filled by the native paint -- which a shell
  launch never runs, so every page but chat opened on "nothing has been read". Each page now treats
  that state as a read owed: Threads, Tasks, Ideas, Goals and Feed ask their own `*.refresh` when
  their snapshot says `loaded === false` (strictly `false`, so an answer that does not say is left
  alone), Upcoming asks `tasks.refresh` for the run it names and `chat.approvals.refresh` for the
  cards waiting on the reader -- only the half its snapshot says is unread -- then asks its own
  snapshot again to paint what those reads left, and a landing approvals read nudges it the way a
  Tasks read does; because that route answers when the read is dispatched rather than when it
  lands, Upcoming keeps following its own snapshot (bounded at 10 s) until the cards are in it, so
  its sentence stays "a read is in progress" instead of flashing back to "nothing has been read".
  Library gained the `loaded` flag its snapshot lacked so it can do the same. An audit of those
  routes (Nov 23, 2026) found the one a page waits on always waits for its read: `threads.refresh`,
  `tasks.refresh`, `ideas.refresh`, `goals.refresh`, `feed.refresh`, `library.refresh`,
  `search.run` and `feed.hero` all answer as `Answer::Later`, and `reply_for` caches the worker's
  answer before replying, so the page's own reply already carries the rows. The exception is
  `chat.approvals.refresh`, which answers as soon as the read is dispatched, which is why Upcoming
  follows it. Goals and Library read their snapshot's `loaded` flag and nothing else -- an empty
  row list alone cannot say whether a listing was read -- so the flag travels on every payload that
  becomes the page's data: its snapshot, its refresh reply and the space-write reply that replaces
  it. A read that lands on an empty account therefore says so instead of reusing the unread
  sentence. Nothing polls: the extra read happens once per open, and the held rows take over as
  soon as one has been read. The hook also holds one in-flight read per page: a page remounted
  while its read runs -- a rail press away and back -- waits for that read and then asks its own
  snapshot again, so one open is one read and the remounted page paints what that read left. While
  that read runs the page's unread state says a read is in progress, because an owed read that
  still says "nothing has been read" reads as an empty account.
- **S3 — Chat surface (2–3 weeks). STARTED Nov 20, 2026: the transcript is ported, read-only;
  GATE CLOSED Nov 21, 2026, and the slices after it extend the page rather than reopen the gate.** This
  slice was pulled ahead of S2's tail (settings, local host): the churn measurement puts 126 of the
  app's ~185 geometry-changing UI commits in chat and shell, so this is the surface that can decide
  S4, while settings (25 commits, 19 geometry) and local host (8, 5) are the quietest in the tree.
  The page renders the native transcript's own three row shapes -- day dividers, bubbles (with the
  service's option pills and attachment chips) and notices -- plus the details panel's account,
  thread and composer status line, all projected from `chat::build_rows`, so the two renderers
  cannot word a turn differently. It is the first page with no refresh command: it follows
  `chat.snapshot`, refilled by every native render *including* the in-place rewrite of a growing
  reply, so the page costs no wire trips, cannot show a different conversation than the native
  window beside it, and needs no second copy of the ticket discipline. It opens from the chat's
  turn menu ("Open in web view"), not the header row, so the port costs the chat header no pixel.
  Five DOM tests (`Chat.test.tsx`) cover the three row shapes and the option pills, the
  unread-thread state,
  the status line, a failed read beside held rows, and -- the reason this page exists -- a reply
  that grows keeping its element: the same DOM node takes the new words, which is the web half of
  the in-place rewrite.

  The page's composer is the slice's one mutating control, and it was built to the rule that made
  the shell worth porting at all: **one dispatcher**. `chat.send` dispatches nothing in `webui.rs`;
  it hands the trimmed draft to a closure the Chat window is opened with, and that closure is the
  controller's own `web_send`, which calls the very `send_text` a press in the app calls -- the
  same `Send` ticket slot, the same receipt closure, the same history reload and quick-poll burst,
  the same quota notice. `send_text` now returns what it did (`Dispatched` or a `Refused` sentence)
  so the page can report a refusal without inventing one, and a refusal keeps the draft. Two
  consequences worth recording: a page opened without the hook has no route to the service at all
  (there is one command entry point, `handle_command_with`, and the tests ask it with `None`), and
  `chat.send` is
  logged on every press like the other wire commands while the polling snapshot is still named
  once per window.

  Stop followed the same rule and needed one honest correction. It is the same control on the same
  circle, and `chat.stop` goes back through the app's own `stop_pressed`, which takes no session
  ticket at all -- the point of stop is that it fires while a send holds `Send`. But the app's send
  is a *dispatch*, about a second long, while the reply streams for many seconds after it: measured
  in the running app, the mirrored `sending` flag was never observed as true, so a page that only
  copied the native card's rule would have shown Stop for a window no reader could hit. Two fixes,
  both recorded here because they are the kind of gap a port hides: the app publishes the flag to
  the cache the moment it dispatches instead of waiting for the next render, and the page keeps
  Stop through the same beat in which it watches fast for the reply. With those, a press sent from
  this window and stopped a second later ended at `status: "Stopped."` -- the service's own
  `cancelled: true`, not an assumption -- and the transcript's last row stayed the reader's turn
  with no reply behind it. **Remaining for S3's gate at that point:** attachments and their
  verified-send receipts, approvals and unread badges -- all closed below, with pictures following
  them, so the gate itself shut on Nov 21, 2026. What held out longest was **dictation**: the app
  records the take, sends it for transcription and puts the words in *its* composer as a draft, so
  moving it meant the page's box following the app's composer instead of becoming a second place
  to dictate into. That arrived on Nov 23, 2026, and is described after the delete below.

  Quote staging came last and cost almost nothing, because the pieces already existed: the page's
  Reply takes the turn's first line through the same cap the app applies, the bar above the composer
  is the app's own reply bar in page form, and the quote rides `chat.send` as data that the app
  guards with `staged_quote` -- one definition, shared with the composer's Reply -- before handing
  it to `send_text` as the native quote. No new command, no second dispatch route, and the quote
  clears on the same two events that clear the app's: the send goes, or the reader cancels. The id
  then rides the send as the stream's `in_reply_to`, the shape the shipped 12.1 client uses; the
  excerpt never travels. A live quoted send from the page (Nov 21, 2026) landed a row whose
  `payload.reply_to_message_id` was the quoted turn's id, with the service's own `reply_to_target`
  beside it, so the target is recorded, not inferred.

  Pictures, approvals and unread badges closed S3's gate (Nov 21, 2026), each by the same rule: the
  page gets no second copy of anything. **Attachments** came in as three commands over the app's own
  staging state. `chat.attach` is the `+` press -- it calls `paste_from_clipboard`, the app's own
  clipboard read, so the page never asks for bytes and the app never lends its clipboard to a
  document; `chat.unstage` drops one chip by name; and the chips themselves ride `chat.snapshot` as
  `staged` (name, pixels, bytes -- the numbers the native chip prints), published the moment the
  paste lands, because an async paste arrives after the render that opened the window. The send
  needed one honest change rather than a second path: `web_send` refused an empty draft, so a
  picture alone could not be sent from the page even though the native card allows it. The press is
  now armed on the app's own composer (`Composer::begin_remote`) -- same in-flight flag, same
  cleared quote, same taken chips, the app's typed draft left alone -- and the verified-send receipt
  needed no new surface at all: `stored_mismatch` already writes a send note, and the note is the
  `status` line the page already follows, so a picture the service stored differently is named in
  the page instead of claimed as sent. **Approvals** are projected from the list the native panel
  paints (`held_approvals_from`, reusing `approval_headline` and `decision_label`), carried in the
  same snapshot as an `approvals` view with `loaded` separating "none waiting" from "not read" and
  `note` carrying the panel's link-first sentence; `chat.approvals.refresh` is the panel's own read,
  and `chat.decide` checks the word against the service's five before `run_decision` -- one decide
  path, and a card leaves only when the app's refill no longer carries it. A press the app cannot
  take at all now answers with that reason (the panel slot is still finishing the last press, or the
  window is signed out) instead of an acceptance: `run_decision` reports it, the page prints it
  beside the card that is still waiting, and the card stays -- a dropped press used to answer ok and
  leave the card looking decided. The press names the approval as `approval_id`, never `id`: the
  envelope's `id` is the reply ticket, and a first cut that reused the name for the approval sent its
  answer to a ticket the page never had, leaving the card disabled until the request timed out. The
  page's channel now refuses any payload carrying `id` or `cmd` for that reason, and a DOM test pins
  a card that stays put with the app's sentence beside it after a refused press. **The unread badge** is
  the listing's own count for the open thread, the number the native sidebar badges the row with,
  shown beside the page title because this page has no list to hang it on; zero means no badge,
  never an invented count. Five DOM tests (`Chat.test.tsx`, 24 in all) cover the chip and its drop,
  a picture-only send, a card's decision and the panel's re-read, the unlinked sentence, and the
  badge; the Rust side covers the projection (native headline, verbatim details, five words), the
  snapshot's approvals merge, every new route once through and refused when closed, and the remote
  send's own flag behaviour (145 app tests). Seen live (Nov 21, 2026): the Chat page opened on the
  same 32 rows the native transcript held (boot 32, rows 32, no script error), and a press of
  `Check approvals` in the page's panel reached the app (`chat.approvals.refresh` in the launch log)
  and repainted from "No approvals read yet." to "No pending approvals." once the app's own read
  landed -- the service reports none waiting on this account, and the page says exactly that   rather than an unread section. A picture put on the X clipboard by another process (a GTK3 owner
  offering `image/png`, 1222×901) was then staged by the page's `+`: the log line `chat.attach`, and
  a chip reading `pasted-1795305595283444620.png · 1222 × 901 · 77805 bytes` beside the page's own
  composer -- the same numbers the native chip prints (the 77805 is the staged file the app encoded
  from the texture, not the source PNG's 71128). And a card was decided from the page: a turn sent
  on the page's composer asking the agent to POST to `https://httpbin.org/post` left the panel
  carrying `Host httpbin.org`, `Method POST`, `Path /post`, `Policy tool_exec` with Allow once /
  Allow task / Allow site / Allow always / Deny; the Deny press logged `chat.decide`, and the app's
  refill then read "No pending approvals." with the card gone. That refill is the only statement
  this path makes about the decision -- the service's own sentence for a decide is not surfaced in
  the page, so the card's disappearance is evidence, not a printed claim. The page printed no
  refusal line, so the busy and signed-out sentences remain covered by their tests rather than by
  this pass.
  The composer's five writes got their one-press-one-write rule on the page (Nov 21, 2026), the
  rule the native card already keeps. Each control claims itself for the length of its write and
  ignores a second press while the first is unanswered: the `+` is not offered at all during a send
  (the app refuses a paste then, because the send already took its pictures), a chip's `×` holds
  every chip while a drop is in flight, Stop is one cancel per press and comes back for a later
  press once the app answers -- the native card allows a second stop, so the page does too --
  Check approvals is one read per press, and a decision holds every card until it lands, which is
  the native panel's own slot rule. The presses still reach nothing but the existing `WebRoutes`
  closures: `chat.send`, `chat.stop`, `chat.attach`, `chat.unstage`, `chat.approvals.refresh` and
  `chat.decide` land in `web_send`, `stop_pressed`, `web_attach`, `web_unstage`,
  `refresh_identity_and_approvals` and `run_decision` -- one sender, one clipboard read, one decide
  path, no route to the session slot or the composer. One sentence was corrected beside the
  guards: `web_attach` answered "The clipboard holds no picture to stage." when the real reason was
  a send in flight, and it now names that reason (the page asks before the wire anyway). Six DOM
  tests (`Chat.test.tsx`, 24 in all) pin a second press on `+`, on a chip's `×`, on Stop (twice: one
  write, then a second write after the answer), on Check approvals and on a second card while a
  decision is unanswered, plus that `+` is not offered mid-send; `installChannel` gained an answer
  delay so a suite can watch a control while its write is still in flight.

  **The turn menu's Delete moved (Nov 23, 2026).** This is post-gate work: S3's gate shut with
  pictures, approvals and badges, and the delete is the turn menu's second press arriving after
  it, so it extends the slice rather than reopening the gate. The page had the send, Stop,
  the clipboard, the approvals and the quote, and the turn menu's second press --
  Delete turn -- was still native-only. It came across on the same rule as
  everything above: one press, one path. `chat.delete` hands the press to
  `delete_pressed`, the very function the native button calls, so the page gains
  no second delete and the app's arm-then-confirm rule is the only one there is:
  a press on either surface arms the latest turn, and the next press on either
  one confirms it. The page does not hold the arming and does not guess which of
  the two presses it is making. The label is the app's own `delete_label`, and a
  new `delete_armed` is the one rule behind the native button's label, the
  page's and the press itself -- the armed id has to still be the latest turn's,
  never a stale one, so a moved-on transcript disarms both surfaces at once. The
  label rides `chat.snapshot` as `turn`, which means a page reading "Confirm
  delete turn" is reporting an app that is really armed, and one reading "Delete
  turn" is not inviting a press that would only re-arm. The label is published
  where the app arms -- `refresh_delete_arm`, the one place the native button's
  own label is set -- as one word of state, whether the latest turn is armed,
  that the snapshot's `turn` view words with the app's own label, so a press on
  the page reads "Confirm delete turn" on its next snapshot instead of waiting
  for an unrelated render to carry it. Refusals needed one
  honest change in the app: `delete_pressed` used to answer nothing at all when
  a send held the `Send` slot or the app was signed out, which is silence a
  page cannot print. It now returns the reason -- "Another send is already in
  flight.", "Sign in before deleting a turn.", and, for a transcript with no turn
  in it, "There is no turn to delete yet." (a press that used to answer nothing
  at all) -- and the native button drops it
  exactly as before, because the panel has no line to put it in; the page prints
  it beside the press and the turn stays. A refused confirm keeps the arming,
  and that was a decision worth naming: the press did not happen, so the
  confirmation was not spent, and making the reader arm the turn again would ask
  them to say the same thing twice on the strength of a transient refusal. The
  arming is still dropped in the one case that matters for safety -- the latest
  turn moving on, which `delete_armed` enforces on both surfaces -- and the
  confirming press that does go clears it as it dispatches. Nothing else about
  the delete changed:
  the confirming press still takes the `Send` slot, and the removal is still
  proven by the app's own history re-read, so the row leaves the page only when
  the app no longer holds it. Two DOM tests in `Chat.test.tsx` pin a
  double press as one write, the row leaving with the app's snapshot, the armed
  label coming from the app, the refusal sentence with the turn and the
  confirmation still there, and the press being absent until its menu opens; one
  Rust test pins `chat.delete`
  through the routes, the app's sentence travelling back, and a window without
  routes saying it cannot make that change.

  The press sits where the native one does -- in the header, behind a `…` pill,
  closed until pressed -- rather than in the details panel where the approvals
  live, and the armed entry is the destructive affordance a delete needs: the
  warning colour, the app's own "Confirm delete turn", and a line naming what
  the press costs. Two accessibility decisions came out of driving it live, both
  the same rule as the harness's: name what you press, and press only what is
  named. A pill carrying `aria-haspopup="menu"` is exposed by WebKit as a combo
  box whose only action is `select` -- the wrong thing to announce and the wrong
  thing to press -- so it is a plain disclosure button with `aria-expanded` and
  `aria-controls`. And `role="menu"` with `role="menuitem"` came out as a menu
  item carrying one *unnamed* action, which no assistive press can address by
  name (and a menu role would promise arrow-key navigation this popover does not
  implement), so the popover is a labelled `group` of ordinary buttons: each one
  a push button with a `press` action, which is what a screen reader and the
  harness both reach. Verified live: the pill is in the header, the page shows
  no `Delete turn` before it is pressed, the menu then holds it, and pressing it
  reads "Confirm delete turn" with the warning line while the transcript stays
  put.
  Pressed live (Nov 23, 2026): the page's `Delete turn` press armed the app and
  the page then read `Confirm delete turn` with its rows untouched -- the arming
  crossed the route in both directions without deleting anything. The confirming
  press is not made here: it deletes a real turn in the account, so that half is
  the suites' and the app's own re-read evidence, not this seat's.

  **Dictation, and one draft (Nov 23, 2026).** The mic was the last chat control the page
  lacked, and the reason it had stayed native was the draft: the app dictated into *its* composer,
  so a page with a box of its own would have become a second place to dictate into. The port
  removed the second draft instead of adding a second destination. The snapshot's `composer`
  view is the app's own composer -- `draft` from `Composer::text`, `dictating` from whether a take
  is running -- published wherever either changes: a keystroke in the native window's entry, a
  page press, a dictation's words. `chat.draft` writes the page's typing into that composer (and
  repaints the native entry), so the box and the native window's entry are one draft; the page
  adopts the snapshot's draft only when it differs from the value both surfaces last agreed on,
  which is how a dictation's words arrive in the box without the page's own typing being
  overwritten by the poll that echoes it. A send clears the shared draft on both surfaces, so
  neither is left holding words the other sent. `chat.dictate` calls `toggle_dictation`, the
  very function the native pill calls: one take, whichever surface started it, and the mic's
  state is read from the app rather than kept here -- it has to be, because a take also stops
  itself after thirty seconds. Nothing else about dictation moved: the words still land as an
  editable draft that the reader reviews and sends, and a refusal or an empty answer still
  speaks in the status line.

  That last point needed a fix the live check found: a dictation's sentence arrives with no render
  behind it, so the page would never have shown "Dictation unavailable: ...". The fix was not to
  push the cached transcript -- that rebuilt every row for one sentence, on every send outcome,
  stop and take -- but to give the line a store of its own. `refresh_notice` paints the native
  window's label and publishes that same `Option<String>` to `status_cache`, which
  `chat_snapshot` merges in the way it already merges the approvals, so a note reaches the
  page for the cost of one sentence and the note is still written once, by the function that
  decides what the native window shows.
  Four DOM tests (`Chat.test.tsx`, 123 in all) pin that typing writes the app's draft and the poll's
  echo does not overwrite it, that a burst of six keystrokes inside one pause costs exactly one
  `chat.draft`, that a dictation landing mid-typing wins over words the page has not sent yet, and
  that the mic reads Stop only because the app says a take is running; two Rust tests pin
  `chat.draft` and `chat.dictate` through the routes and the closed-window refusal, and pin a note
  arriving in the snapshot while the held rows stay untouched.

  The draft write is the hottest path in the app, so it is the one place the page batches rather
  than writing through: every keystroke would repaint the native window's own entry, and the
  first cut did exactly that. A burst now flushes on its pause (200 ms) and a burst that never
  pauses flushes a beat later (600 ms), so a sentence costs one command or two rather than one
  per letter; a blur and an unmount flush what is still pending, so leaving the box or the page
  does not strand the native window's entry behind the reader. Agreement holds in both directions by
  construction rather than by timing: `lastSynced` moves when a write goes out, not when a key is
  pressed, so a snapshot that differs is the native window's own change and is adopted -- and
  adopting **cancels** the pending write instead of following it, because writing the reader's
  stale words afterwards would clobber the dictation that just landed. The app meets the
  batching halfway: `web_draft` returns without touching anything when the entry already holds
  those words, so an echo of a write costs no repaint and no second publish. Not verified live:
  this seat cannot type into a WebKit entry (the accessory text interface is not exposed for it),
  so the burst count, the adoption and the cancellation are the DOM tests' evidence; the page's
  box and its mic were seen live, and the app's side of the write is the same `web_draft` the
  suites drive. Live: the page's mic press reached the app's toggle (`chat.dictate` in the launch
  log) and the app's own sentence landed in the page's status line -- "Dictation unavailable: no
  microphone recorder found." on this seat, which has none, so the take itself and the words
  landing in the box are covered by the tests and the transcribe path's own publish rather than
  by a recording here.

  **The take to words, attempted (Nov 23, 2026): still not evidenced, and the reasons are the
  app's, not the seat's.** The recorder half is solved: a stand-in `parecord` on `PATH` (a shell
  script that writes a real 16 kHz mono 16-bit WAV to the file last in the app's argument list,
  then sleeps until killed) satisfies `find_recorder` and `Recording::start`, so a press on the
  page's mic starts a take (`Listening -- press again to stop.`, the pill reading `■`), the second
  press stops it, `Recording::stop` reads the file, `strip_wav` accepts the audio, and
  `transcribe` takes its `Op::Voice` ticket and prints `Hearing the take back...`. Everything up to
  the service is observed.

  What stops there is the service, in three separate ways, each reproduced outside the app:

  1. **The app records the wrong rate.** `voice::SAMPLE_RATE_HZ` is 16000 and the recorders are
     asked for 16 kHz, but the route now refuses that rate: driving
     `scripts/muse_account_bridge.py` directly with a 16 kHz take answers
     `gateway status=400` / `` `sample_rate_hz` must be 24000; got 16000. Resample before sending:
     this route does not convert.`` The route wants 24 kHz.
  2. **At 24 kHz the route itself fails upstream.** A 24 kHz take (the same speech resampled,
     `sample_rate_hz=24000`) is accepted by the gateway and then answers `gateway status=500` /
     `failed to open dictation session: streaming asr upstream closed the session` -- for three
     different clips, with and without lead-in silence, so it is not the sample. That is the
     service's ASR upstream, not this client.
  3. **The transport caps a take at about 1.35 s once it is 24 kHz.** `muse.py`'s gateway sends the
     body in one Noise frame, and `noise` refuses anything over 65535 bytes, so a 24 kHz body
     longer than ~1.3 s raises `NoiseInvalidMessage: Data must be bytes and less or equal 65535
     bytes in length` and is classified `bridge_failure`. A 5 s take failed this way; only ~1.3 s
     reached the route at all. A real 24 kHz dictation therefore cannot be sent whole by this
     client, independent of the outage above.

  And in the app the request never finishes at all: the native window stays on
  `Hearing the take back...` past its 90 s budget, and `op-timing.log` records no
  `op=dictate` line in any run -- the request never reaches the host, so no completion
  and no refusal ever arrives and the draft is never filled. That is a fourth defect, in the
  client's host path rather than the service's, and it is why the port's claim that one draft
  is filled still rests on the suites rather than on a take. The stand-in recorder and the
  driving script are throwaway `/tmp` files, not repo fixtures; turning them into one would be
  worth doing once the rate and the hang are fixed.
- **S4 — Shell decision. STARTED Nov 22, 2026: the shell is a web page.** Either keep the GTK
  chrome (rail, menus, dialogs, a11y) permanently, or replace it with a Tauri window. This is the
  only stage that forces a WebKit decision (4.1 now, or Tauri 3 later).

  **The shell, ported (Nov 22, 2026).** `Shell.tsx` is the native window's three columns with no
  native window around them: the rail, the page list and one page's content, in a document of its
  own. It is opened from the native drawer's `Shell` button and asks nothing new of the pages, each
  of which already asks its own `*.snapshot` over the same channel, so the shell cannot show a page
  anything but the state the app holds -- there is no shell-side copy to go stale. The two lists it
  draws come from Rust: `pages::shell_pages()` is built from `pages::PAGES` and `pages::title()`, so
  a page cannot appear in the rail and go missing from the page list; the drawer also prints the
  account and the build stamp the native drawer carries. The rail's icons are the app's own SVGs
  (`apps/muse/assets/icons`, read with Vite's `?raw`), not a second icon set: while both rails
  exist they look the same. A page with no web component is still listed and named as such ("This
  page has no web view yet") rather than hidden, which is the honest state for anything the port
  has not reached. Four DOM tests pin the rail and drawer counts to the app's list, the first page
  opening, a press mounting the ported component and asking *its* snapshot (and unmounting the
  page it replaced), the mark moving in both lists, and the missing-page wording. Live on this
  seat: the shell window opened from the running app, `{"rail":10,"drawer":10,"current":"Chat",
  "title":"Chat"}` from its own probe, the chat page drawn from the app's held state
  (`/tmp/muse-shell.png`, `/tmp/muse-shell2.png`).

  **The pages' writes moved (Nov 22, 2026).** `WebRoutes` gained five routes -- `set_policy`,
  `reset_connector`, `host_grant`, `host_start`, `host_stop` -- behind the seam the Chat window
  already used, and `settings.policy.set`, `settings.connector.reset`, `localhost.grant`,
  `localhost.start` and `localhost.stop` are the commands that reach them. The Settings window,
  the Local host window and the shell open with those routes; the read-only pages still pass
  `None`, and a write arriving there is refused by name ("this window cannot make that change"),
  which is now a test. The flip table moved out of the chat panel into `pages::policy_next`, with
  `pages::policy_update_args` beside it: the panel's press and the page's press read one table, and
  the page sends the row it shows rather than a word it chose. `run_settings_update` and
  `run_connector_reset` answer with the app's sentence now, so a page press that arrives while
  another change holds the ticket prints "Another settings change is already in flight." instead
  of doing nothing; the native press keeps its silence, because the panel has no notice line. The
  page holds the connector reset's arming (first press arms, a repaint disarms) and the
  one-press-one-write rule: the whole policy section waits while one change is in flight, since
  the app holds one ticket. Granting still opens the app's own `FileChooserNative` -- a page cannot
  browse the disk, and the folder is the person's choice -- so `localhost.grant` answers once the
  dialog is up and the grant, or its refusal in the host's own notice line, lands in the next
  snapshot. Start carries the page's consent box as data and the host refuses without it; stop is
  the native stop's own call, and the page drops its consent with the session. Six new DOM tests
  in the Settings and Local host suites (103 in all) pin one write per press, the row's own label
  and value on the wire, the app's refusal sentence, the two-press reset, the consent and
  read-only choices travelling with the press, and stop resetting consent; five Rust tests pin the
  shared flip table, the command-to-route dispatch, the refusal sentence, and that a window
  without routes cannot write. Live: both windows opened from the running app with real routes,
  the host page drawing its consent box and its three presses (`/tmp/muse-host-writes.png`), the
  Settings page in its honest unread-policy state (`/tmp/muse-settings-writes.png`). Not pressed
  live: this seat cannot inject input into a WebKit view, and a real flip would change the
  account's policy, so the writes are covered by the suites rather than by a press.

  **The drawer's chrome and the key map moved (Nov 22, 2026).** The shell now draws what the native
  drawer drew: a search entry, a new-chat press, the page list and the History rows. History is the
  panel's own listing, read through `history.snapshot` (`WebRoutes::history`) and worded by
  `pages::history_text`, which the native row reads too -- the untitled placeholder, the pin mark
  and the unread count cannot fork. A press on a row is `history.open` and the new-chat press is
  `chat.new`, both `WebRoutes::open_thread`: the native activation's own `switch_thread` without the
  page stack the shell does not have, so the shell's row opens exactly the thread the native row
  would, and the listing is re-read after the open and on every page visit, the native sidebar's
  rule. A window without routes cannot read History and says so ("this window cannot read history")
  instead of claiming an empty account, and an empty listing is worded as the listing's own
  emptiness. The drawer's words reach the Search page through `Search`'s new `initialQuery`: they
  are typed into the page's box and its own Run stays the one wire read, which is what the native
  entry point does -- it opens the page, it does not search for the reader. The keyboard map is on
  the window, so a press lands wherever focus is: Ctrl+K reaches the search entry, Ctrl+N a fresh
  thread, Ctrl+, Settings, F6 and Shift+F6 walk this window's three panes (rail, drawer, page -- the
  native map walks four), and Escape leaves the search box and nothing else, since the shell has no
  drawer to fold. Six DOM tests (107 in all) pin the rows and their mark, the open and the fresh
  thread, the search hand-off without a read, every key in the map including the pane walk, the
  unread-History sentence, and the empty listing's wording; four Rust tests pin the History read
  and opens through the routes, the refusal without routes, the shared row wording, and the rows
  riding in the shell's boot. Live: the shell opened on this seat with real routes, its drawer
  drawing the search entry, the new-chat press, the page list and the History section
  (`/tmp/muse-shell-chrome.png`). Not pressed live, for the same reason as the writes: this seat
  cannot inject input into a WebKit view, so the presses are covered by the suites.

  The dialogs are pages now, on the same one-press-one-write rule as every other surface: the
  update card in Settings presses `update.check`/`update.install` into the app's own updater (the
  page's labels are the native buttons' own), the sign-in surface presses
  `signin.press` -- `connect`, `browser`, `cancel`, `choose` -- into `signin`'s own
  `validate_link`/`save_saved_connection_in` and the same isolated browser worker with the same
  `Cancellation`, and first run is `firstrun.snapshot`, two lines with nothing to press. The Local
  host page's per-write Allow/Deny, saved write permission and Clear log ride `localhost.decide`,
  `localhost.policy` and `localhost.clear_log` into the controller's own methods.

  The two-window update check was a repeatable script, not a one-off on a seat:
  `scripts/settings-two-windows.py` (retired Dec 2, 2026, along with its three CI rounds) started
  the app under a throwaway config that copies the saved link, opened the native Settings page and
  its web view, and pressed Check on each card through the accessibility trees -- no pointer
  injection and no window stacking to get wrong. It set `MUSE_SHELL=gtk` and that is why it is gone: the
  campaign checks the shell window only. Its rounds moved to
  `scripts/settings-update-shell.py` (Dec 2, 2026), which drives the shell window's own Settings
  card through AT-SPI and runs in CI where the old rounds ran: busy step read while the feed answer
  is paced, the offered build named with the feed's build and size, the asset staged (same bytes,
  executable) into the cache stage, the Restart press refused on a harness copy (the asset would
  write a marker; it stays absent and the app stays up), and a feed that is not a release answered
  in the app's own words with no download offered. It launches the app itself with `APPDIR` set to
  a throwaway directory, seeds the saved link the way the old script did, and clears `MUSE_SHELL`,
  so it cannot drift back to the native window. A third round is the real relaunch the old
  `--restart` round owned: with `MUSE_UPDATE_RESTART=1` and `APPIMAGE` naming a throwaway launcher
  copy, the Restart press runs the staged asset, and that asset hands over to a build that is not
  the one under test: a real copy of the harness binary, `muse-staged-<tag>`, with the tag appended,
  so its file and its digest both differ from `target/debug/muse`. The copy's marker records the tag,
  the staged asset's path, the pid it inherits, its own path and its sha256; it exports
  `MUSE_WINDOW_BIN` at this checkout's window and bakes the seat's `LD_LIBRARY_PATH` back in (because
  `relaunch_verified` strips that variable for an AppImage child), then execs itself. The round
  requires the marker to name that copy (and not the binary under test), `/proc/<pid>/exe` to be that
  copy, the old process to exit 0 while that pid stays up, a fresh shell window under a new id whose
  `_NET_WM_PID` descends from that pid, that copy's own stderr log to show `muse: opening the shell
  window` with no GTK fallback line, and the launcher copy beside the app to hold the staged bytes.
  The copy's log has to identify the build and not merely show a window: every launch writes
  `muse: build <sha> tag=<tag> exe=<path>` as its first stderr line, `tag` taken from
  `MUSE_BUILD_TAG` (`untagged` when unset), and the round reads that line out of the copy's log and
  requires the marker's tag, the copy's own path, that the line comes first, and that it differs
  from the line the replaced copy logged (`tag='untagged' exe=…/target/debug/muse`) -- so the log
  alone tells the staged build from the harness binary. Three negative runs prove the legs: with the
  relaunch disabled (the script edited to launch without `MUSE_UPDATE_RESTART`) the round fails with
  `the staged asset never ran: no marker was written`; with the harness binary staged as-is it fails
  with `the staged build is byte-for-byte the binary under test`; and with the copy started without
  `MUSE_BUILD_TAG` it fails with `the staged build's log names tag 'untagged', not the staged tag
  …`. It cannot pass on a refusal, on the old binary coming back, or on a copy that does not say
  which build it is. **The rounds below in this record describe the
  retired two-card harness; the shell check above is what runs now.** By default it
  feeds the app a release JSON on disk (`MUSE_UPDATE_FEED`) whose asset is a `file://` path, paced
  by `MUSE_UPDATE_DELAY_MS` so the busy step can be read on both cards, so a dev build reaches
  the offered sentence (`A newer build is available: <build> (<size> MB).`, figured from that
  feed) and the staged `Restart to update` state without the network --
  harness-driven, so those rounds are regression cover, not live-feed proof; a Restart press in
  that copy is refused rather than relaunching the binary under test. `--feed
  real` runs the release API instead and asserts only that the cards agree. It also opens a second
  Settings web view before the download press and requires every window to show the staged state;
  that round is what caught the window registry keeping one weak reference per page, so the older
  window was never nudged again (a defect in the native page windows, fixed then and carried by the
  shell's own pages) -- `OPEN_WINDOWS` now holds every window a page opened and prunes
  the ones the reader closed. Another round opens that second view while a check is still in
  flight, so a page whose first snapshot is a busy one is covered too: it must paint `Checking for
  updates…` with `Working…`, must not be left on that step, and must settle on the native card's
  own status that the round reads at that moment, not on a constant it hoped for. A
  further round presses Check twice a double-click apart, once on the native card and again on the
  page: the app's busy flag refuses the second press with `An update check is already running.`,
  paints that sentence on both cards, the first check still lands and neither card is left on
  `Working…`. Every other round presses once, and a press the app swallows -- refused, or a busy
  step that never appears -- fails it: retrying was how a real defect could hide behind the
  harness's own patience, and the page's habit of checking itself on open is why the rounds wait for
  the app to be idle before pressing instead of pressing and hoping. For that refusal to be reachable at all both check buttons stay pressable while a
  check runs -- an install or a restart still takes the native one out of reach -- instead of the
  press disappearing into a disabled button, and the page shows the same sentence because it is the
  app's status as well as the page's own refusal line, not a message the page invented. That line
  belongs to the step it was refused in: the next snapshot whose status differs clears it, so a
  refusal never sits beside a button that works again, and the round asserts no refusal line
  survives the settled check. With two windows already open, the
  script then presses Check on the native card and requires every window to take `Working…` and
  leave it for the same answer -- an older window that the registry stopped nudging never moves at
  all, which is what that round caught. `--no-appimage` drops `APPDIR` instead: the app is then a
  copy that updates through its own channel, so both cards must read that sentence and show neither
  a Check nor a Download press -- which is why neither surface draws the check button for such a
  copy, a greyed button being a press nobody can act on. The eligibility is the app's, not the
  views': both updater entries -- `do_check` and `do_update_action` -- ask `running_as_appimage()`
  before anything else and refuse with that same sentence, so a press reaching either from another
  caller cannot start a check or a download. Three last rounds break the
  seam's own files -- a directory where the feed was, a feed that reads but is not release JSON,
  and the feed's asset removed -- and require both cards to carry the app's failure sentence
  (`Update check failed: …`, `Update feed returned invalid data.`, `Update download failed: …`) and
  a press afterwards to work again, since the seam otherwise only ever serves a healthy release.
  The download round does not stop at the staged sentence: it reads the path out of
  `Update downloaded to …`, then checks the file itself -- the feed's asset name, the asset's own
  bytes, and an executable mode -- so a staged state that is announced but not installable fails
  the round instead of passing on the words alone.
  One round is opt-in (`--restart`), because it replaces the copy it runs under: the same harness
  release is staged into a throwaway copy of the binary, the Restart press is taken for real, and
  the staged build has to take over -- it records the path it was started from and stays up, the
  old process and its window must be gone, and the file a launcher would open must now hold the
  staged bytes. That is the only place the relaunch itself is driven; the two-window rounds still
  refuse it so they can never move the binary under them.

  What still needs the native window, in the order it has to happen: the folder chooser a page
  cannot be (`FileChooserNative`, opened by `signin.press` `choose` and never a list the page
  would invent); the update's relaunch, which replaces this copy with the verified download and
  exits it -- the page asks for it over `update.install`, but the process that goes is the
  app's; the native window's own chrome -- its menu, focus and a11y pane -- is GTK's, and the
  shell's key map is a page's map, not a window's until the window on screen is not GTK's; and
  a page still cannot read the disk, so every file the app opens starts from a native chooser.
  Removing GTK is the last step of that list, not the first: deleting `pages.rs`'s builders
  today would delete the reference the port is checked against on live data, and the 165 Rust
  tests that assert the native rows are still the only assertion of most page behaviour.
  The Tauri spike below prices the window swap that has to land before a single line of GTK can go.

  **Tauri 2 spike (Nov 21, 2026, throwaway, outside the tree).** Three source files on tauri 2.12.7 /
  wry 0.57 / tao 0.37 loaded the unmodified `apps/muse/ui/built/app.html` with the same
  `/*__BOOT__*/` substitution `document()` does, served over `tauri://localhost`, and it rendered:
  the app's own `CHAT_PROBE` came back through the channel as
  `{"rows":2,"boot":2,"channel":true,"dpr":1,"err":"","ua":"... AppleWebKit/605.1.15 ..."}` with no
  script error, under `libwebkit2gtk-4.1.so.0.21.10` (WebKitGTK 2.52.6, GTK 3.24.41, libsoup 3.4.4)
  with its own `WebKitWebProcess`/`WebKitNetworkProcess`; the Xwayland window was also captured as a
  picture of that page -- rows, composer, approvals panel, and the two status lines only a reply can
  paint. Timings: window built at 94-115 ms and the first page command at 688-735 ms on Xwayland,
  94 ms and 1164 ms on Wayland. **Two channel mappings worked.** Page to native: an
  `initialization_script` rebuilds `window.webkit.messageHandlers.muse` on
  `__TAURI_INTERNALS__.invoke("muse_command", { request })`, and because it runs before the page's
  module the page's own 2 s `chat.snapshot` poll arrives through it. Native to page: both resolving
  the invoke's return in the shim and the app's own `window.museReply(id, reply)` through
  `WebviewWindow::eval` with `postMessage` fire-and-forget, which the spike's second build used
  alone -- so the page's ticket protocol survives unchanged. That matters because `Answer::Later`
  polls the GTK main loop over `Rc<Chat>` state that is not `Send`: an async command is not a
  drop-in, an eval from the main thread is. Boot: the substitution was then moved into a custom URI
  handler (`muse://localhost/chat`), so one template is served per request with its own payload --
  two windows in one run got `served_to: "chat"` at 1133 ms and `served_to: "library"` at 1173 ms
  from 186,991- and 186,447-byte documents of the same inlined bundle, and both rendered from it
  (the chat window's two rows, the Library window's `1 of 1 items` card), which also showed the
  page's own mount re-read replacing boot data exactly as it does under the app. The navigation lock
  maps to `on_navigation`. Risks: wry 0.57 has no
  `HardwareAccelerationPolicy` equivalent -- the setting the GTK view uses to stay capturable on a
  GL-less seat -- leaving only the `WEBKIT_DISABLE_*` environment variables (this seat captured fine
  without it); a Tauri shell would run GTK3/WebKitGTK 4.1 beside the GTK4/6.0 app, two renderers for
  one page; and the page gains an origin (`tauri://localhost`) plus `__TAURI_INTERNALS__`, while
  app-defined commands are not gated by Tauri's capabilities, so one command named `muse` routed
  into `handle_command_with` stays the only gate.

  **Wayland presentation is verified.** KWin's own `ScreenShot2` refuses an
  unprivileged caller (`Error.NoAuthorized`), and neither `grim` nor `spectacle` is installed, so
  the capture went through `org.freedesktop.portal.Screenshot` with `interactive: false` -- the GTK
  portal backend is the only one this seat registers -- and it returned a full-screen PNG with no
  prompt: the wry window on `kwin_wayland`, page drawn (title, both rows, composer, approvals
  panel), at `window built at 88 ms (gdk backend: wayland)`, 1107 ms to serve the document and
  1158 ms to its first command. It is the desktop through the portal rather than a per-window API,
  and the portal writes into `~/Pictures`; the file was moved to `/tmp` for this check.

  **The window, in the tree, and the one thing it cannot do.** The spike now lives in the tree as
  `apps/muse-window`, a workspace member that is not shipped: a Tauri 2 window serving the app's own
  shell document over a `muse://` handler built from the committed bundle, booted from the app's
  `shell.snapshot` and forwarding every page command to the running app over the `spike-cmd` Unix
  socket, where `handle_command_with` answers it against the state its window has painted. The first
  attempt put the window inside the app binary behind a `tauri-shell` feature, with the GTK 4 state
  layer initialised first. That cannot work, and GTK says so on this seat:

  ```text
  Gtk-ERROR **: GTK 2/3 symbols detected. Using GTK 2/3 and GTK 4 in the same process is not supported
  ```

  -- `SIGTRAP` before the window exists, whichever side initialises first, because tao/wry are
  GTK 3 + WebKitGTK 4.1 and the state layer is GTK 4 + WebKitGTK 6.0. So S4 is not a window swap: it
  is a process split, and the socket hop is paid even after all the page work is done.

  Measured on this seat, Xwayland, debug build, both windows reading the same app state. Both
  columns run from process start: the GTK app opens its shell window as the process comes up rather
  than from a 2 s hook, and each figure is three runs, which is why ranges appear where the runs
  disagreed.

  | | GTK shell window (WebKitGTK 6.0) | Tauri window (`muse-window`, WebKitGTK 4.1) |
  |---|---|---|
  | document ready | 549 ms (486, 549, 616) | 717 ms (697, 717, 1056) |
  | first command | 589 ms (528, 589, 662) | 827 ms (816, 827, 1405) |
  | `chat.snapshot` answered | 113-139 us in process | 1.2, 1.8 ms end to end -- 14 ms on the run whose page was coldest |
  | `history.snapshot` answered | 18 us | 0.41, 0.44 ms -- 10 ms on that same run |

  What each column includes is now the same thing: one cold process, one window, one document, one
  first command. GTK's number carries building the app's state, whose native window is present
  68-89 ms after build; the Tauri window carries GTK 3 + wry + WebKitGTK 4.1 initialisation, its
  own window build (136-306 ms) and the boot fetch on the socket, since it has no state layer to
  read. The Tauri window is the slower one to first command on this seat (by roughly 1.4x at the
  medians, and by 2.4x on its worst run), and it never gets the GTK window's advantage of arriving
  into a process that has already paid for its toolkit. The command cost is the honest part of the
  split: a read goes from tens of microseconds to about 1.5 ms, 15-20x, still under a 60 Hz frame
  and invisible inside a 2 s poll.

  a11y, walked twice with each window focused and settled (children through
  `org.a11y.atspi.Accessible.GetChildren`, roles through both `GetRole` and `GetRoleName`, the walk
  repeated four seconds apart with `org.a11y.Status IsEnabled` on, application and window names as
  AT-SPI reports them). The two engines expose **the same tree for the same document: 128 nodes
  each, 73 of them named, and the same numeric roles** -- `GetRole` 43 x62 (push button), 73 x39,
  110 x7, 85 x7-8, 83 x3, 79 x2. The wrapper differs as the windows do: the GTK window adds
  `application`, `generic` and `text box` nodes, the Tauri one a `frame` and three `filler`s. What
  does not compare on this seat is `GetRoleName`: it answers an empty string for 123 of the GTK
  window's 128 nodes and 124 of the Tauri window's, so a name-only walk reads as "no roles" under
  either engine. The numeric roles are what a client maps, and those match.

  That corrects this note's first count. Its 440- and 563-node trees were the app's **native GTK 4
  window** -- 149 labels, 106 buttons, 32 list items -- not the web page: `muse`'s 568 nodes are
  that window (about 439) plus the shell window's 128, and a second Muse instance on the seat
  showed the same 440. WebKitGTK 4.1's page tree is therefore not poorer than 6.0's for this
  document. What a Tauri shell really takes away is the native window's widget tree from the
  process -- those ~439 GTK nodes -- and it leaves a reader a second application, across a process
  boundary, to reach the app's own tree.

  Nothing native was deleted for this: the GTK window, the pages and the shell are untouched, and
  `apps/muse-window` is a window with the app's answers on a socket.

  **S4 decision table.** The page work is common to all three -- S2/S3 port pages into WebKit
  views whoever owns the window -- so only the shell, its integrations and its rework are priced.
  Estimates are the doc's above; the numbers are this seat's spike.

  | | Stay on GTK 4 / WebKitGTK 6.0 | Tauri 2 now (GTK 3 / WebKitGTK 4.1) | Wait for Tauri 3 |
  |---|---|---|---|
  | **Cost** | No shell work. S2/S3's page work is the shared cost; S5 packaging and the parity-bug tail remain. | The doc's ~9-11 weeks, of which 5-7 (read-only 3-4, chat 2-3) staying also needs; the Tauri-only delta is ~4-4.5 (shell 1-1.5, integrations 1, tests/a11y/packaging/Wayland 2). | Nil until it ships, then the same ~4-4.5 delta and a second S4; a draft, breaking milestone with no date. |
  | **Engine split** | One engine: the bundled WebKitGTK 6.0 the Feed frames and Library previews already use. | Two generations while migrating, and they cannot share a process -- measured: GTK aborts on the mixed symbols, so the shell is a second process over a socket; at the end either a second WebKit in the bundle or the Feed frames forced down to 4.1 (the doc's risk 3). | One engine, GTK4 + 6.0, in one process -- the only option that removes the split and keeps GTK4. |
  | **a11y** | AT-SPI on real widgets; the 98 GTK assertions stay authoritative until each page's DOM test replaces them, and P9 is unchanged. | ARIA on 4.1's tree -- measured the same 128-node page tree with the same numeric roles as 6.0 for the same document, so the page is not the loss; the native GTK widget tree (~439 nodes) is what a Tauri window does not have -- chrome a11y from GTK 3; the doc's risk "(4) the P9 accessibility gate getting harder". | ARIA on the 6.0 tree with no second engine; the DOM cost matches Tauri 2, the chrome is no worse than today. |
  | **Wayland risk** | Works on this seat today; S5 still owes the "native Wayland, not XWayland" gate either way. | The doc's blank window / `AcceleratedSurfaceDMABuf` / Wayland `Error 71` hit NVIDIA and Wayland first. Spike: window built 94-115 ms, 1164 ms to first command against 688-735 ms on Xwayland on that build (816-1405 ms in the in-tree run above), layout proven and **presentation verified** by a portal capture (KWin's own `ScreenShot2` refuses with `Error.NoAuthorized`; no `grim`/`spectacle`), and wry has no `HardwareAccelerationPolicy` guard. | Same class as Tauri 2 minus the 4.1 gap; nothing measured on it yet. |

  Reading the table: staying is the only option whose cost is already being paid and the only one
  with no engine split. Tauri 2 is the only one available now, and its price is a second WebKit
  generation and a harder a11y gate rather than a shorter project. The table moves only if S1-S3
  demonstrably cut layout churn (the measurement the decision below waits for), or if Tauri 3 ships
  a released GTK4/6.0 target that can be measured on this seat.

  **The window is the app's window (Nov 23, 2026).** S4's remaining question was who owns the
  window at launch, and the answer in the tree is the Tauri one: `cargo run -p muse` opens the
  React shell as the app's window, the GTK window is never presented, and the native shell stays
  compiled as the fallback and the reference. Nothing about the page contract changed -- every page
  still asks its own `*.snapshot` through the same channel, and every press still reaches the same
  route in the app.

  Three changes got it there, and they are worth naming because they are the shape of the S5 work:

  - **The bridge is the parent's pipes, not a socket.** `apps/muse/src/web_shell.rs` spawns
    `apps/muse-window` as a child and answers it on its own stdio: the window writes `{"id","cmd"}`
    lines to its stdout, the app writes `{"id","reply"}` and the one control line (`{"raise":true}`)
    to the child's stdin, and the child exits when the app's pipe closes. The spike's
    `MUSE_SPIKE_CMD` socket and its `spike-cmd` feature are gone: a pipe carries no ambient
    authority, so the page's command surface -- sends, decisions, grants -- is reachable only by
    the process the app spawned.
  - **The state layer runs headless.** The GTK window is still built (its widgets are the state the
    pages read) but never presented, the shell's first page is visited once so the chat's own reads
    land (`pages::show(&ctx, "chat")`), the first-run dialog's work runs without a dialog, and the
    child's closing quits the app -- with no native window on screen, the shell window is the only
    surface there is. A second launch raises the window through the same pipe instead of building a
    second one.
  - **The boot payload is a first paint, and the app pushes the rest.** The app's first
    `shell.snapshot` is answered before its transcript and thread reads land, so the payload leaves
    `account` empty until the app has a real name for the session (the pages print their own "Sign
    in" for an empty one). The chat cache is where that name arrives, so it is where the window
    hears about it: the first time `cache_web_chat` has a name, the app writes one `{"boot":{...}}`
    line on the child's stdin -- the payload `shell_document` starts from, its History read through
    the window's routes -- and the window hands it to the page's `window.museShellBoot` hook, the
    same nudge Settings uses for an unread policy. That hook only exists once the page has mounted,
    so the shell also asks `shell.snapshot` once at mount, the way every page asks its own
    snapshot, and a push that beat the hook is found there instead of lost; the window treats a
    push that arrives before its own boot answer as the boot, being the same payload and the newer
    one. Nothing polls and nothing asks twice, so an idle window costs no traffic and an account
    with nothing to read shows its unread History instead of prompting; on this seat the drawer
    read "Lotus" with its six rows from that one push.

  Selection is `MUSE_SHELL`: `tauri` forces the shell window, `gtk` forces the native one, and
  unset picks the shell window when it can -- a window binary (`MUSE_WINDOW_BIN`, else beside the
  app, else the dev checkout's `apps/muse-window/target/...`) and a usable saved link. Either
  refusal logs its reason and opens the native window, so a clone without the shell window built
  is never windowless; a window that starts and closes before answering a single command is the
  same case, and the app stays native from then on. That selector is the binary's own fallback and
  nothing here drives it: `scripts/muse-gui.sh` returns the shell window, has no flag that selects
  another, and clears `MUSE_SHELL` so an inherited value cannot choose the native one (Dec 2,
  2026). The Settings script that set `MUSE_SHELL=gtk` itself is gone. Seen live on this seat (Xwayland): the
  shell window is viewable (the geometry is the reader's now -- see "The window's size is the
  reader's" below), the native `muse` window is `IsUnMapped`, the boot came from the app in 0 ms,
  the first page command was answered in 84 us, and the drawer then filled with the account and
  its History rows.

  **A fresh clone signs in in the window (Nov 23, 2026).** The last refusal in `web_shell::choose`
  was the saved link: sign-in was still a page in a GTK window, so an unlinked clone opened the
  native window and never saw the shell. The window now opens on the sign-in page instead -- the
  app names its first page over `MUSE_WINDOW_PAGE`, the window asks that page's own snapshot and
  serves the same bundle with `page: "signin"`, and the app answers it with `signin_surface`, which
  is the page's own validation, save and isolated browser flow installed before the first command.
  The one-time setup runs at that point rather than behind a dialog, because the page's own
  defaults are its product. A saved link then builds the app (`show_main`, the same call the native
  sign-in surface makes) and the app writes one `{"show": <shell boot>}` line: the window keeps
  that payload, reloads, and the protocol serves the shell from it. The switch is one document in
  one window, so there is no second window to close and no moment with neither surface up; a name
  the app reads before the link lands is not pushed to a page with no drawer. A window that dies
  before answering any command still falls back to the native sign-in, the surface that can carry
  a link without one.

  **The whole account lifecycle is the window's (Nov 23, 2026).** Sign-out came across on the same
  rule as sign-in: one press, the app's own state reversal, one `show` line. `pages::sign_out` is
  now the only clear, the native Settings button calls it too, and `settings.sign_out` carries a
  page press to it; the Settings page offers the button its footer used to say stayed native. The
  press clears the saved link, retires the chat panel (`Chat::retire`, so its timers stop reading
  and its paints stop writing state the next panel owns), empties the held chat so the drawer
  cannot keep the name it just lost, then installs the sign-in surface's own routes and writes
  `{"show": <sign-in boot>}`: the same window, reloaded onto the sign-in page, with no GTK window
  to fall back to and no restart. Signing in there runs the same `show_main` and `show_shell` a
  fresh launch runs, so the second life of the window has no second code path -- and the drawer's
  History read, the chat read and the approvals read all start again from the new link.

  The drawer itself now keeps every page: the page list is `flex: 0 0 auto` with no inner
  scroller and no fade mask, so all eleven pages sit at their own height and none is dimmed by a
  mask over a row the reader could press; History is the part that continues past the fold, and
  the drawer scrolls as one, which is the native drawer's model. Row padding is a touch tighter
  than the rest of the drawer so the list plus the History heading fit a 700px window.

  **The window's size is the reader's, not a constant (Nov 23, 2026).** A first launch opens the
  window on the primary display and maximizes it there; every later launch restores the size,
  position and maximized state it was left in. One file carries that for both windows,
  `$XDG_CONFIG_HOME/unofficial-muse-for-linux/window-state.json`, written by the Tauri window on
  every resize, move and close (`apps/muse-window/src/window_state.rs`) and by the GTK fallback
  window on close and maximize (`apps/muse/src/window_state.rs`). The literals that used to fix
  the window at 1100x700 are gone from both paths: the Tauri window sizes itself from the saved
  file or from the primary monitor before maximizing, and the GTK window sets its size from the
  file and maximizes when there is none. Both keep a 900x600 floor, the smallest window the
  drawer's page list and History were built for. A saved size below the floor, or a file that
  cannot be parsed, counts as nothing saved; a position is restored only when both coordinates are
  there, and only the Tauri window can place itself (GTK 4 may not choose a position on Wayland,
  so the fallback carries the position the other window wrote but never invents one). The state is
  scoped by the XDG config home, so a test home starts from its own geometry instead of inheriting
  the seat's. Measured here (Xwayland, primary 2436x1523 at +4309+2161): before, every launch was
  1100x700 floating; now a fresh launch is a 2436x1415 client inside the maximized frame on that
  display, and a 1200x820 window moved to +300+240 came back 1200x820 at +300+281 (its frame at
  +300+240) after a close and relaunch.

  **The folder chooser and the update card are the window's too (Nov 23, 2026).** The last two
  presses that left the shell are gone. A folder is chosen on a sheet inside the window: the page
  asks `folders.list` for one level of subfolders and the app answers by reading them (folders
  only, never files), the same sheet serves the session folder on sign-in (`signin.press`
  `choose` records the answer in the state `signin::validate_link` and the snapshot read) and a
  Local host grant (`localhost.grant` now carries the chosen path, and the controller's grant is
  the press's answer). No `FileChooserNative` is opened from a page press any more. The updater's
  card is the shell Settings page's: `update.check` and `update.install` are the panel's own
  `do_check` and `do_update_action`, attached to the shell window's routes with the same
  `update_press_routes` the native card uses, and `settings.snapshot` projects the live
  `UpdateCheck` the presses change, so the card offers its presses before any native paint has
  happened. Seen live at the window: the sheet listed the app's own folder, stepped into a
  subfolder and back, its answer landed in the Session folder field and in the saved link's
  `config_dir`, and Connect switched the window back to the shell with the account's data; the
  Settings card checked (the offered sentence, on the harness feed's own build and size),
  downloaded a staged build from that feed, and its Restart press relaunched -- `update.install` answered twice, the app exited into the verified
  child, and the window went with it.

  **The folder sheet can make the folder it stands in (Nov 23, 2026).** The native chooser this
  sheet replaced offered Create Folder, and the sheet did not: a person whose session folder does
  not exist yet could not get one from inside the app, because `folders.list` only reads. The
  sheet now carries a name field and a Create press (`folders.create`), and the app owns the
  rules: one name, no separators and no `.`/`..`, a parent that is a folder and not a file, no
  recursion past the folder the sheet stands in, and the folder it makes is 0700 -- the bridge's
  own privacy rule (`insecure_config`) refuses anything a neighbour could read. A missing parent
  is made with it, because a first launch's own session folder does not exist until something
  writes in it and the sheet opens on exactly that path. Seen in the packaged AppImage on a fresh
  `XDG_CONFIG_HOME` with no link, where that path did not exist yet: the sheet opened on it, a
  typed `parity-session` plus Create made `…/account/parity-session` at 0700, the sheet stepped
  into it, "Use this folder" put that path in the Session folder field, and Connect saved a link
  whose `config_dir` is that folder. That folder held the same session, so the drawer listed the
  account's threads, the row "Rowyn" opened its transcript, and a message typed into the composer
  (`chat.send answered in 420us`) appeared in that conversation and was answered there. The
  session itself was carried into the new folder rather than signed in again: the browser flow
  needs a person, so the copy stands in for the sign-in the sheet's folder would otherwise get.

  **A conversation started from that folder is that folder's (Nov 23, 2026).** The folder sheet
  proved a message could be sent, not that the app could begin a conversation: nothing in the app
  had ever called `AccountClient::start_session`, so "New chat" only cleared the open thread, and a
  draft send went to `send(None, ...)` -- no session, no id to adopt, and the new chat never
  appeared in either drawer. The send worker now starts the session when the window holds no
  thread, sends into the id the service answers with, and hands that id to the UI: `switch_thread`
  opens it, `adopt_thread` puts the started chat at the head of the held listing (title "New chat"
  until the service names it, as the web's New chat does), and `drawer_refresh` pushes the shell
  drawer the listing that has it -- the once-only boot push is cleared so the second one lands.
  Seen on the packaged AppImage (86,084,088 bytes, build `e092116a`) with
  `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` all under one clean home: the sheet made
  `…/account/fresh-chat`, Connect saved a link whose `config_dir` was that folder, and that
  folder's own `op-timing.log` carries the pair `op=start_session conn=control ok=1` /
  `op=send ok=1` for the first message. The drawer showed the new row \"New chat\" ringed as the
  open thread, with the message and the reply in the transcript (`Thread e72f1a23...`); the push
  line reads `boot pushed by the app ... (account \"Lotus\", 9 history rows)`, one more than the
  eight it started with. A real quit and relaunch read it back: the drawer listed
  \"Drawer check for folder sheet (1 unread)\" -- the service's own title for it -- and opening that
  row showed the same message and reply in `Thread e72f1a23...`, with every other conversation
  (\"School\", \"Rowyn\", the earlier sheets' chats) still listed and untouched.

  **The three deferred packaged checks are closed (Nov 23, 2026).** Each was driven on the built
  `dist/unofficial-muse-for-linux-x86_64.AppImage` with a clean `XDG_CONFIG_HOME`, not on the dev
  build.
  *Geometry restores across a real quit.* A fresh launch opened maximized (2436x1415 client at
  +4309+2202 on the 2436x1523 primary). Unmaximized and resized to 1180x820 at +150+170 the app
  wrote `{"height":820,"maximized":false,"width":1180,"x":150,"y":170}`; the window was then
  closed the way its own close button does (`WM_DELETE_WINDOW`, `muse: the shell window closed`,
  the process exited), and the next launch logged
  `window built at 112ms (1180x820 at Some((150, 170)), maximized=false)` with the client at
  1180x820 and no `_NET_WM_STATE_MAXIMIZED_*` — the size and place a person left, not the
  maximized default.
  *The folder sheet works end to end* — see the paragraph above: folder made in the sheet, chosen
  as the session folder, the conversation opened from that folder's account, a sent message landed
  in it, and the reply came back to the same row.
  *The native GTK search list opens its conversation.* On the packaged app's native window (a
  check recorded before the shell-only rule; that window is no longer a check surface),
  the Search page ran "Rowyn" (typed through the entry's accessible `EditableText`, since this
  seat delivers no synthetic key events to a GTK window) and painted its rows, each titled with
  its conversation and lined with the matched snippet. Pressing the first row ran the row's own
  `chat.switch_thread(id)` and `go_chat`: the window left Search, the title became "Learn about
  lotus" with its transcript, and the drawer marked that row — the same press the shell window's
  Search page makes through `history.open`.

  **The retired panel's memory and packaging are closed (Nov 23, 2026).** A sign-out no longer
  leaks the chat panel: the app owns the live panel in one thread-local slot (`app::hold_chat`),
  and once `web_shell::install` has replaced the session's page routes that slot is the panel's
  only strong reference, so `app::release_chat` on sign-out drops it. Seen in the packaged app:
  `muse: the retired chat panel is released (1 strong reference(s) at release)` right after
  `muse: signed out; the window switches to sign-in`. The shipping bundle carries the window too:
  `scripts/build-appimage.sh` builds `apps/muse-window` as its own project and installs it beside
  `usr/bin/muse` *before* linuxdeploy's deploy, so that step's closure collection brings the
  window's GTK 3 / WebKitGTK 4.1 libraries in, and the 4.1 helper tree is copied beside the 6.0
  one (the doc's risk 3, accepted for this slice; S5's paragraph below records the patch story);
  the native GTK 4 window stays the fallback where the window cannot come up. What keeps
  the two generations apart is the library-path filter: every entry under `APPDIR` is now dropped
  from the child's `LD_LIBRARY_PATH` along with the WebKit 6.0 and toolbox paths, and a test pins
  it. The bundle carries the icon set at 16/32/48/64/128/256/512, the desktop entry and the
  AppStream metadata, and the app finds `muse-window` beside itself (`window_binary`'s first
  candidate), never in a `target` directory.

  Measured on the packaged artifact itself -- `dist/unofficial-muse-for-linux-x86_64.AppImage`,
  86,071,800 bytes, run with `APPIMAGE_EXTRACT_AND_RUN=1` on a clean `XDG_CONFIG_HOME`: the first
  launch opened 2436x1415 at +4309+2202 inside the maximized frame on the 2436x1523 primary
  display (`_NET_WM_STATE_MAXIMIZED_VERT/HORZ`); unmaximized, moved to +300+240 and resized to
  1200x820, the close wrote `{"height":820,"maximized":false,"width":1200,"x":300,"y":240}` and
  the relaunch restored 1200x820 at +300+281 (the client; its frame at +300+240). In that same
  installed app the Settings card checked the live feed
  ("A newer build is available: a6ed625 (79.4 MB).") and, with
  the harness feed's asset, downloaded into the cache's `muse-updates/` stage and offered "Restart
  to update"; and sign-out -> the
  folder sheet (`folders.list`) -> "Use this folder" -> Connect saved a link whose `config_dir`
  was the sheet's answer and switched the window back to the shell with the account's rows.

  The Tauri bundler carries the window's own metadata (`apps/muse-window/tauri.conf.json`:
  identifier `org.kythos.MuseWindow`, product name `Muse Shell Window`, the 32/64/128/256 icon
  set, a hidden desktop entry) and `npx @tauri-apps/cli@2 build --bundles deb` produces
  `apps/muse-window/target/release/bundle/deb/Muse Shell Window_0.1.0_amd64.deb` with the binary
  at `usr/bin/muse-window`. It is a component, not the app: Tauri bundles one binary, and this
  window owns no state, which is why its desktop entry is `NoDisplay=true` and the installable app
  is the AppImage. The AppImage's own linuxdeploy step needs the container image (see
  [building](building.md)); a rootless workstation cannot deploy a GTK 4 runtime it does not have,
  so `scripts/repack-appimage.sh` reuses a released AppImage's runtime tree and repackages this
  checkout's binaries, sidecars, icons and metadata with the same appimagetool step.

  What remains is `apps/muse/src/pages.rs` itself -- still the reference the pages are checked
  against, and still most pages' only assertion -- not a missing feature. The update card's real-feed
  check is answered (Nov 23, 2026), and the earlier "never settles" reading was two defects in the
  app, not a sandbox block: `webui::settings_updates_changed` and `settings_policy_changed` nudged
  only separate Settings page windows (`nudge_page` walks `OPEN_WINDOWS`, which holds no entry for
  the shell), so a press answered in the app -- `muse: update check answered: This build is up to
  date.` -- while the card kept painting `Working…` and never re-read the state. Both now also call
  `web_shell::page_changed("settings")`, which rides the pipe to the window, and `muse-window`'s
  `nudge_script` answers `settings` with `museUpdatesReady()` and `musePolicyReady()`. The second
  defect is the reason no answer would ever have come from a silent feed: the fetch had no bound of
  its own. `do_check` now carries a 45-second deadline that answers `Update check failed: the feed
  did not answer within 45 seconds.`, the shared agent bounds connecting at 15 seconds, and ureq's
  `proxy-from-env` feature is on so a seat behind a proxy reaches the feed at all instead of
  bypassing it. Locally built bundles also stamp `UMFL_BUILD_SHA` now -- `scripts/build-appimage.sh`
  and `scripts/repack-appimage.sh` default it to `git rev-parse HEAD`, printed at build time -- so
  `local_sha()` is no longer `None` and the answer compares the checkout against the feed instead
  of always reading up to date.

  Read at the packaged artifact, clean `XDG_CONFIG_HOME`, `APPIMAGE_EXTRACT_AND_RUN=1`, no
  `MUSE_UPDATE_FEED`: Settings -> Check for updates answered `A newer build is available: a6ed625
  (79.4 MB).` (`muse: update check answered: A newer build is available: a6ed625 (79.4 MB).`) and
  painted that sentence with a `Download update` press -- the feed's rolling AppImage is built from
  `a6ed625`, this bundle from `e092116` -- and the card's button returned to `Check for updates`
  rather than staying on `Working…`. The sentence names what the feed holds because the panel would
  otherwise say only that something newer exists: the identifier is the feed's built commit
  (`update::short_build`, seven characters) and the figure is the release asset's own `size`
  (`update::asset_size_mb`, MiB to one decimal, 83,249,656 bytes -> 79.4 MB), both read from the
  release JSON by `update::parse_release` and carried in `ReleaseInfo` into the update state, which
  `settings.snapshot` projects to the card. A feed whose asset carries no size renders `A newer
  build is available: <build> (the feed reports no size).` instead of dropping the figure silently;
  `update.rs`'s tests pin both sentences. An unstamped build answers `This build is up to date.`
  the same way (that is what a missing `local_sha()` reports, and what the check read before the
  scripts stamped a commit; the comparison itself is covered by `update.rs`'s own tests). The
  failure path was driven live too, by giving the packaged app a dead proxy
  (`HTTPS_PROXY=http://127.0.0.1:9`, honoured because the app now reads the proxy its other traffic
  uses): the card painted `Update check failed:
  https://api.github.com/repos/mrtrickdotorg/unofficial-muse-for-linux/releases/tags/appimage-latest:
  Connection Failed: Connect error: Connection refused (os error 111)` and its button came back to
  `Check for updates`, so an unreachable feed is an answer, not a busy step. The suspicion that the
  bundle's TLS roots or runtime tree blocked the fetch is disproved by the app's own ureq stack
  inside the extracted AppImage environment: DNS 10 ms, `GET` the feed 200 in 78 ms, and 197 ms on
  the host -- the network was never the problem.

- **S5 — Packaging and gates.** Packaging is done for the AppImage (both binaries, icons, desktop
  entry, metadata; `scripts/build-appimage.sh`) and for the window's own `.deb`; the Flatpak
  manifest, CI's container build and the native-Wayland/screen-reader checks still re-run against
  the new build.

  The AppImage half landed Nov 25, 2026: the builder container carries the GTK 3 /
  WebKitGTK 4.1 dev stack beside the 6.0 one, `build-appimage.sh` builds
  `apps/muse-window` by manifest and installs it beside the app binary (where
  `web_shell` looks first), and linuxdeploy deploys its library closure into the same
  AppDir. The 4.1 helpers ride in `usr/lib/webkit2gtk-4.1` with the same treatment as
  the 6.0 set — RUNPATH on the helpers and injected bundle, the library's compiled-in
  helper path patched to a staging path (`/tmp/.webkit2gtk-4.1-umfl`) that the app
  links on launch beside the 6.0 stage — and `patch-webkit-path.py` now refuses to
  package unless both generations were patched. The bundle therefore carries both
  WebKit generations (the doc's risk 3, accepted for this slice). Still open in S5:
  the Flatpak manifest, and the native-Wayland and screen-reader gates against the
  shipped shell window.

S0–S3 are the same work under either end state (GTK shell or Tauri shell), which is why they are
staged before S4 rather than after it.

## Decision recorded here

Not started, and not recommended as one step. The immediate step is **S0**, because it is the part
that addresses the actual complaint (the look) with no rewrite, and it produces the stylesheet every
later stage depends on. S1 is the cheapest experiment that can justify or kill the rest.

Revisit the full port if, after S1–S2, the web pages demonstrably cut layout churn (the last 120
commits contain 45 layout/metric fixes and 91 UI-touching commits) — that is the measurement that
would settle it, rather than another app's appearance.
