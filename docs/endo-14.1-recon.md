# Endo 14.1 recon — frozen reference and parity evaluation

Recon date: Nov 30, 2026 (UTC). This page freezes the Muse-for-Mac **14.1** reference
artifact, evaluates the Linux client's feature set against it, and orders the work that
would close the remaining gaps. The acceptance contract stays [the full-port goal](full-port-goal.md);
the row-level state stays [the feature matrix](feature-parity.md); this page is the 14.1
evidence layer under both.

## 1. Reference artifact (frozen)

- File: `Muse-14.1.dmg` (98.7 MB), extracted `Muse Installer/Muse.app`.
- Identity: `com.meta.endo` "Muse" — `CFBundleShortVersionString` 14.1,
  `CFBundleVersion` 1124369063, `LSMinimumSystemVersion` 15.0, universal Mach-O
  (x86_64 92.5 MB + arm64 77.7 MB slices), code-signed, `@rpath/Sparkle.framework` 2.10
  self-update (SUFeedURL appcast), `EndoCrashpadHandler` crash helper
  (`Contents/MacOS/EndoCrashpadHandler`), `embedded.provisionprofile`, VPN/Documents
  usage descriptions in `Info.plist`.
- The entire product UI is the **Hatch web app**: `Resources/hatch/index.html`, a 44.2 MB
  inlined React/Webpack bundle shown in a WebKit window (WebKit.framework 625.1.29);
  46 application locales (`Resources/hatch/i18n/`, 9,277 English UI strings);
  `Resources/markdown-editor.html` (482 KB) for note editing; `Resources/falco_declared_events.txt`
  (the declared telemetry vocabulary — dictation, RTC calls with e2ee/raised hands/group,
  passkeys, node operations, install); `Resources/hatch/metaconfig.json` (72 client
  parameter gates). The Mac menu is exactly the web menu, confirming the roadmap's frame
  ("the web menu *is* the canonical desktop menu") for 14.1.
- Hashes: Info.plist `bb5b4068…`, hatch/index.html `ab629d8d…`, metaconfig.json `9b52a202…`,
  markdown-editor.html `73039b8d…`, MacOS/Muse `58a90110…`.

## 2. REA evidence

- Native stack — `rea trace-dylib-resolution` on `MacOS/Muse`: evidence
  `ev_87f2d7464261ac6b04f28b91886101d34cedd499486b025495bb1b3c8eca6efe`
  (complete coverage; both slices parsed; findings none).
- Web layer — `rea analyze-javascript-application` on `Resources/hatch`: evidence
  `ev_2ce07b0abf30350e5ad4380c9e0c51526ceaa149b28f6ffe157b49a3f9739c55` over parent
  `ev_ee838a6adad5181f9bf50d013f04f1d312ff26d89b4ca2820ed1f1a65e421e9b`
  (48 relevant files, 76,159,688 text bytes read, 0 parse failures). The analyzer's own
  boundary: the 3 inline JavaScript bodies inside `index.html` "were not analyzed", so no
  semantic route graph was produced — every route/feature claim in this page is a literal
  grep of the shipped text (authority `shipped-artifact`), not an inference.
- Mac-only analyzers (`inspect-plist`, native tools) are unavailable off-macOS
  (`capability_unavailable` / `native-macos`); the plist read in §1 is a direct
  `plistlib` parse.
- Reproduce: `7zz x Muse-14.1.dmg -oextracted`, then the two `rea` commands above.

## 3. Native capability surface vs the Linux client

| Mac 14.1 (dylib evidence) | Capability | Linux client row | Status |
|---|---|---|---|
| WebKit 625.1.29 hosting hatch bundle | The product UI itself | Web UI in the WebKitGTK shell | parity by design |
| Sparkle 2.10 | In-app self-update | `update.rs` + rolling AppImage publish | parity |
| UserNotifications | Notifications | GDBus `Notify` path + headless reminder runner | parity |
| AVFoundation/AVFAudio/AudioToolbox | Audio, dictation | `voice.rs` dictation (16 kHz, fallback chain) | partial — §5 M3 |
| AuthenticationServices | Passkey login, one-tap (gates `hatch_web_sessionless:enable_passkey_login`, `one_tap_login_killswitch`) | Isolated-browser login, plaintext session jar | partial — §5 M5 |
| CallKit, AVKit, CoreMedia, Network | Native voice/video calls, screen share (`falco` `ls_rtc_*` events) | none | boundary — §5 B1 |
| Vision, VideoToolbox, CoreML, Metal | Local media/ML | no desktop equivalent on either side | boundary |
| NetworkExtension/CoreWLAN, CoreLocation (weak) | Network/location context for reminders | Matrix row 25 documents service-side boundary | boundary |
| libsqlite3, Crashpad | Local store, crash reporting | our stores; no crash reporter | n/a / open |

## 4. Web-layer inventory vs the client matrix

| 14.1 bundle literal (count in index.html) | Client matrix row | Status |
|---|---|---|
| `chat.stream` 16, `chat.cancel` 4, `chat.mark_seen` 5, `reactions.toggle` 4, `session.start`/`session_op` 4 | Row 1 conversation & history | parity |
| `tasks.list` 13, `tasks.runs` 16, `tasks.delete` 4, `tasks.subscribe` 1 | Row 2 scheduled tasks | parity (14.1 adds `tasks_list_redesign` gate — surface only) |
| `egress.approvals`/`egress.approval`/`.decide` 17/17 present (the pin's approval routes; the older "`chat.decide`" spelling is not in the pin — approvals are `egress.approval.*`, resolved by M1) | Row 5/6 approvals, Upcoming | parity; M1 done |
| `artifacts.list`/`pin`/`share`, `spaces.share` 21, `spaces.unshare`/`delete` 2, `spaces.export_html` 2 | Rows 12–13 Library & spaces | parity (share flow present in 14.1 UI) |
| `goals.list` 10, `goals.get` 3, `goals.update` 3 | Goals | parity |
| `fs.write` 3, `fs.delete` 2, `memory.search` 2 | Rows 8–11, 17 local host / memory | parity (Linux-native surface; the CVM strings show the Mac's `fs.*` targets its cloud computer, not the desktop) |
| `voice.dictation` 4, `/v1/asr/duplex` (streaming dictation), `avatar.video`, `hatch_voice_*` gates (embodiment, avatar switching, announcement) | Row 17 voice | partial — §5 M3 |
| `connectors.list`/`connect`/`accounts_link` (3+ literals) | Row 14 calendar/mail connectors | re-probe §5 M4 |
| `/v1/credentials/catalog|register|list|delete|capture` | Row 15 browser/form filling | probe §5 M2 |
| `model.get`/`model.set` — no literal in the bundle UI | P9 model picker | evidence unchanged; stays blocked on `model.set` body |
| usage meter — no `usage` route literal (only generic tokens) | P9 usage warning | unchanged: no route, nothing to surface |
| plan/steps — no plan route literal | P4 plan view | unchanged: no data source |
| `rtc`/`webrtc` present (calls UI shipped); no client route literal | Calls | boundary §5 B1 |
| Gates only: channels (`whatsapp`/`telegram`/`messenger`/`texting`), shopping (PDP save, try-on, duffel travel), maps (`map_vector_style_*`), CVM subscription (upgrade/downgrade/migrate), Link device, feed infinite scroll, surveys | no row | boundaries §5 B2 |

## 5. Parity plan

**M1 — Freeze & re-mine (this doc).** Diff the pinned bridge route table (258 routes)
against 14.1 bundle literals and add a dated 14.1 column; record newly observed shapes
(`/v1/asr/duplex`, `/v1/credentials/*`, `connectors.*`, resolved `chat.decide` spelling).
Gate: every new shape is a literal from this artifact; nothing guessed; the diff names what
disappeared from the literals as "rename candidate", never as removal.
**M1 done (Nov 30, 2026):** the shipped method registry was extracted from the bundle
(444 methods; full table kept in scratch, not vendored) and diffed against the pin —
188 new methods, 2 rename candidates (`feed.ingest`, `feed.unit.share`), 1 path diff
(`connectors.accounts_link` gains `?capabilities={capabilities}`). Evidence:
[docs/endo-14.1-routes.md](endo-14.1-routes.md). New families of interest: `chat.delete_message`,
`computer.preview`, `browser_task.clipboard.*`, `email.mailbox.*`, `avatar.videos`,
`credentials.capture.update` + `external_provider.*`, `browser.lease*`, `client.runtime_state`.

**M2 — Credentials & form filling.** Probe `/v1/credentials/catalog|register|capture`
(request shapes, one probe under the existing discipline). If recorded: a credentials vault
+ autofill proposal behind fresh detail-specific approval (mirrors the Mac's credentials
catalog; sits under safety rule 8). Exit: one real autofill completes only after approval.
**M2 reads done (Nov 30, 2026):** bridge read ops `credentials_catalog`/`credentials_list`
with a secret-withholding projection and 7 offline tests landed; the full recorded surface
and the write/autofill boundaries are in [credentials-vault-proposal.md](credentials-vault-proposal.md).
Writes stay unbuilt until a live probe records their bodies; autofill waits on the browser
bridge grant.

**M3 — Dictation streaming.** Probe `/v1/asr/duplex`; upgrade `voice.rs` from single-shot
(`dictate` op) to streaming if the shape records, keeping the 30 s cap and the recorder
fallback chain. Exit: an end-to-end take through the duplex route (needs a seat with a mic).
**M3 shape recorded (Nov 30, 2026):** the bundle ships the duplex endpoint literally as
`wss://shortwave.meta.ai/voyager/v1/asr/duplex` with `PCM_16KHZ` format, 32 ms chunks
(3000 × 32 ms budget) and a declared server-notice vocabulary (`ingress_below_real_time`,
`no_ingress_activity`, `audio_backlog_too_large`); the PCM capture is a separate chunk
(`dictationPcmCapture-…`). The **auth handshake** the web app uses against that wss host is
not recorded in the visible bundle, and per the standing rule an unrecorded shape is never
guessed — so single-shot `voice.dictation` remains the shipped path and the duplex upgrade
is staged behind one live probe of that handshake (needs a session and a seat with a mic).

**M4 — Connectors re-probe.** `connectors.list` answered 500 in the pinned table; the 14.1
UI ships the connector surface (`connectors.list`, `connect`, `accounts_link`), so re-probe
once. If it answers, wire the existing CalDAV/IMAP rows to the connector-shaped UI.
Exit: a real provider connector executes a read (not a send) end to end.
**M4 reads done (Nov 30, 2026):** the 14.1 consumer records the exact call shapes —
`connectors.list` sends `{surface, capabilities}` where the shipped capabilities literal is
`"credential_forms_v1"`; `connectors.connect_info` sends `{id, capabilities}`; a link press
sends `connectors.accounts_link` `{id, capabilities}` and answers `{link_url, action}`;
`scope_link` sends `{id, method}` plus an optional `account_id`. Bridge read ops
`connectors_list` (the recorded capabilities shape, surface optional) and `connectors_get`
(listing-id in the path) landed with tests; the P7 blocker 500 surfaces as itself
(`bridge_failure`), and nothing connector-shaped is built until it answers.

**M5 — Session keyring.** Move the plaintext session jar into the Secret Service behind the
explicit decision already recorded (matrix safety rule 5). No route work; the app's posture
change is the gate.
**M5 done (Nov 30, 2026):** the keychain is now the durable session copy and the private
jar the runtime channel. On every successful `connect` the bridge mirrors the session cookie
into `org.freedesktop.secrets` (label "Unofficial Muse session", keyed by config dir);
when the jar is missing at connect, it is materialized from the keychain — never
overwriting an existing jar — with the exact header/row layout the login helper validates.
Best-effort by design: seats without a Secret Service (or without secretstorage/jeepney
installed) degrade to `no_keyring` and keep today's behavior; a refusing keyring never
fails a session the file already proves. `keyring_clear_session` is available for the
future revoke/clear surface. Six offline tests drive a dict-backed fake with the live
backend's contract; the live-keychain round trip is staged for a seat with a secret service.

**M6 — Shell & distribution (existing P9 remainder).** AT-SPI live read, Flatpak built and
installed end-to-end on a real seat, native-Wayland verification.
**M6 progress (Nov 30, 2026):** the AT-SPI read probe shipped as
`scripts/at-spi-probe.py` (python3-gi Atspi; attaches to the running window, walks the
accessible tree, prints names/roles/widget names, and distinguishes "probe cannot run"
from "names not heard" by exit code — the CI Python images already carry
`python3-gi gir1.2-atspi-2.0 at-spi2-core`). The Flatpak manifest parses and its layout is
unchanged; the end-to-end bundle install, the live AT-SPI read and the native-Wayland run
remain seat-gated and are recorded here as pending, exactly as before.

**B1 — Calls: record as boundary.** CallKit/WebRTC RTC surface is native + service-gated
(`ls_rtc_*` events, no client route). Building it would require evidence the service exposes
a recordable route from a desktop client; until a probe records one, unavailable must stay
unavailable (goal contract). Same for camera/photo/location (no route; matrix row 25).

**B2 — Channels, shopping, maps, CVM internals, Link, passkeys, surveys: record as
boundaries.** Each is a gate-gated surface on the service or on hardware (Link) with no
desktop-route evidence; the client's job is to surface what the service offers, not to invent
the shapes. Passkey login is the one rebuttal candidate: `one_tap_login`/`passkey` literals
exist, but the login path is our isolated browser — revisit only with recorded shapes.

## 6. Rendering directive — owner, Nov 30, 2026

**React is the only view.** The GTK-widget page renderers (`pages.rs` / `chat_view.rs`
drawing the same pages in GTK 4) are a retirement program, not a parallel UI to maintain:
the GTK 4 window stays only as a shell that renders the React bundle — the fallback role
it already plays — and the deletion proceeds in CI-verified steps, with the renderers'
behavior tests re-homed to the webui suite first. The visible dual-draw copy is already
gone (Nov 30, 2026): "following the app", the "Web UI slice of the port" footers, and the
"native page / open it in the app" empty states were removed or reworded to single-view
user copy; the remaining footers (Threads, Library, Local host, Settings) keep only
behavioral guidance.

**Retirement audit (Nov 30, 2026, second pass).** A read-only coverage audit mapped every
GTK renderer behavior test to its webui-suite twin: ~90% are already twinned (both sides
share the same `pages::` projection/wording helpers, so one test covers the other's
behavior), and the deletion order is fixed — land the remaining twins, delete the
arm-machine and shared-wording tests, delete the chat transcript widget tests, delete
the GTK-shell chrome tests that die with the shell chrome, delete renderer-internal
infra tests, then delete the dead renderer code while keeping every helper `webui.rs`
calls. Slice progress:
- **Master-chat launch re-homed** (`353db49`): `primary` rides the webui HistoryRow end to
  end, and the React shell lands the account's master chat exactly once at launch —
  primary row, first-row fallback, nothing for an empty account; non-navigating landing
  so a launch never stomps a press, and a landed read is final so polls cannot re-open.
- **Chat attachment type rule pinned in the UI suite** (this commit): a renamed non-image
  still rides `chat.attach_blob` byte-for-byte — the app's magic-byte read decides.
- **Ideas action notices (next slice, contract):** the GTK-only `execute_notice` /
  `react_notice` pair has no web twin because the React Ideas page ships no action
  presses yet. The twin is a small feature with an async-state contract: presses call
  the app's own `idea_execute` / `idea_engagement` / `idea_feedback` ops through new
  `ideas.execute` / `ideas.react` dispatches (mirroring the approvals decide worker
  pattern — `page_begin`/`dispatch`/`page_accept`), the notice words stay declared
  Rust-side (the shared `pages::` fns) and ride the ideas snapshot per-row, refusals
  surface as the notice, and an accepted execute re-reads the roster (the idea became a
  task). Only then do the GTK ideas tests leave.

## 7. Ordering rules (unchanged from the roadmap)

Existence proof before breadth; policy before capability; reuse before new surfaces; the
loop before the shelf; one route probe per phase, first.
