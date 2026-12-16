# Endo 15.1 recon — frozen reference and parity delta

Recon date: Dec 6, 2026. This page freezes the Muse-for-Mac **15.1** reference artifact,
evaluates the Linux client against it, and orders the work that would close the gaps the
14.1 page did not see. The acceptance contract stays [the full-port goal](full-port-goal.md);
row-level state stays [the feature matrix](feature-parity.md); the 14.1 evidence layer stays
[endo-14.1-recon.md](endo-14.1-recon.md).

## 1. Reference artifact (frozen)

- File: `Muse-15.1.dmg` (105,080,615 B), `sha256 2fb1e512bbdf8577054fcd18da33a3a1d9af676606e5658b0833fa84d61c30f8`.
  Payload `Muse Installer/Muse.app`; 68 `Resources` entries, 46 locales, 407 app-bundle nodes
  (REA inventory), universal Mach-O.
- Identity: `com.meta.endo` "Muse", `CFBundleShortVersionString` 15.1,
  `CFBundleVersion` 1131854369, `LSMinimumSystemVersion` 15.0, built with SDK `macosx27.0`
  (Xcode 27A9275), Sparkle **2.10.0** (2064) unchanged.
- Binaries: `MacOS/Muse` 172,377,280 B (x86_64 slice 93,267,520 + arm64), plus
  `EndoCrashpadHandler` and **two new helpers**: `EndoLockedUseGuardian` (803,312 B) and
  `EndoLockedUseInstaller` (278,352 B).
- Hashes: `Info.plist f8bac725…`, `hatch/index.html 78e950c8…`, `hatch/metaconfig.json
  157b8e08…`, `MacOS/Muse 33015605…`, `EndoLockedUseGuardian 31de8569…`,
  `EndoLockedUseInstaller d967c6a4…`.
- Web layer: `Resources/hatch/index.html` 44,686,266 B (14.1: 44.2 MB), 46 i18n files,
  **9,682 English strings** (14.1: 9,277; +405 leaves). `metaconfig.json` carries
  **79 client gates** (14.1: 72). `hatchReleaseNotes/` ships empty. `falco_declared_events.txt`
  keeps its 42 event families (no new family names; `endo_dictation`, `hatch_node_operations`,
  `ls_rtc_*` unchanged).

### REA evidence

- Container: `ev_89e1e46eb424c94dd1bb1b069d56d2d0799aa68b576fc4c073eef7aa8d0d6787` (DMG root;
  child inventory requires macOS, so the payload was extracted with `7z x` and inspected on
  disk — the same boundary 14.1 recorded).
- App bundle: `ev_ae276a75fa59a51fd13cb05b2f72bf4586d14ae67c76020ce4da6fb8eb372061`
  (407 nodes / 418 occurrences / 409 edges, no integrity contradictions).
- Native linkage: `ev_8adee86dd6e2654b94bb2acaa9af183ed943c117bf6f2a3cf6130e40eb5c82c3`
  (`trace_dylib_resolution` on `MacOS/Muse`: 180 edges, 90 unique images, both slices parsed,
  findings none) and `ev_7fb5e271fab30f90ab71c77602a59a06850b89470648283b1d48b06e7dc5e163`
  (`EndoLockedUseGuardian`: 64 edges, 32 unique images).
- `inspect_macho` and other native-macOS analyzers are unavailable off macOS
  (`capability_unavailable`); entitlements and code-signing details remain unknown, and
  `open_binary` refuses the bundle because `Info.plist` declares no `CFBundleExecutable`
  (the executable is named by the bundle layout, not the plist).

## 2. Native capability delta vs 14.1

Frameworks newly linked by `MacOS/Muse` (14.1-linked framework set from the 14.1 page):

| New framework | What it implies for the app |
|---|---|
| EventKit | system Calendars **and Reminders** access (read + full access descriptions) |
| Contacts | address-book read and **update** (`NSContactsUsageDescription`) |
| Photos | photo/video sync for "content understanding and media editing" |
| Speech | speech-recognition permission declared separately from dictation audio |
| LocalAuthentication | biometric/passcode gate (pairs with Locked Use) |
| ScreenCaptureKit | native screen capture (14.1 recorded capture as a cap-boundary) |
| ServiceManagement | launch-at-login / helper registration |
| PDFKit, ImageIO | in-app PDF/image rendering for attachments and previews |
| CryptoKit, MetricKit, OSLog | platform crypto, performance metrics, unified logging |
| SwiftUI, Combine, Cocoa, Carbon | UI shell and Apple Events/AEDesc plumbing |
| Metal, MetalKit, MetalPerformanceShaders | avatar/video rendering and shaders |

New `Info.plist` surface: `NSAppleEventsUsageDescription` ("send messages and emails, manage
notes, and organize your inbox"), `NSCalendarsFullAccess`, `NSRemindersFullAccess`,
`NSContacts` (read and update), `NSPhotoLibraryUsageDescription`, `NSSpeechRecognitionUsage`,
`NSLocationWhenInUseUsageDescription`, `NativeLoginAppID`/`NativeLoginClientToken`,
`HatchReleaseNotes*` keys, a second `hatch` window URL type, and an exported
`com.meta.prototypes.endo.attachment-reference` UTType.

**Locked Use is a new native subsystem.** `ENDOInternalLockedUse = 1`,
`com.meta.endo.locked-use` support directory, an **authorization plug-in**
(`com.meta.endo.lockeduse.authorization`) that owns the unlock policy, a screensaver/global
unlock policy it replaces and restores, saved recovery data, and refusal sentences for
MDM-managed lock screens, conflicting policies, and unsafe ownership. `EndoLockedUseGuardian`
links AppKit/SwiftUI/Observation, IOKit, Security, SystemConfiguration and Metal — an
overlay/guard app, not a screen-time framework (no ScreenTime/ManagedSettings linkage).
The web bundle pairs it with a CVM PIN surface (`CvmPinLockedScreen` chunk,
`cvm_pin_recovery_help`, `cvm_gate`, `cvm_migration`, `cvm_waitlist`).

## 3. Web-layer delta

15.1 still ships its method registry, in backtick values this time
(`{method:\`…\`,httpMethod:\`…\`,path:\`…\`,service:\`…\`}`): **580 objects, 471 distinct
methods**. A first pass that searched only for double-quoted `method:"…"` missed it and read
the bundle as registry-less; the corrected parse (brace-aware, backticks consumed whole) is
what this page reports. Diff against the pin: **256 of 258** pinned methods are present with
an unchanged verb and path — only `connectors.accounts_link` gained
`?capabilities={capabilities}` — and the two pin names with no 15.1 entry are
`feed.ingest` and `feed.unit.share`, the same rename candidates 14.1 named. **215 methods are
new**, led by `peers` (39), `email` (19), `voice` (15), `peerSpaces` (14), `spaces` (13),
`connectors` (11), `browser` (8), `browser_task` (7), `artifacts` (5), `egress` (4),
`sharing` (4), `travelers` (4), `computer` (3), `credentials` (3), `hotels` (3). Call-site
literals (`sendRequest(\`<name>\`)`, 123 distinct / 149 calls) are a second check, not the
source of record.

**The largest new family is `peers.*` — 39 registry entries, the "Connections" product:**

| verb | path | method |
|---|---|---|
| GET | `/peers/status` | `peers.status` |
| GET | `/peers` | `peers.list` |
| GET | `/peers/connections` | `peers.connections.list` |
| GET | `/peers/connections/{connection_id}` | `peers.connections.get` |
| GET | `/peers/connections/{connection_id}/related` | `peers.connections.related` |
| GET | `/peers/connections/{connection_id}/resources` | `peers.connections.resources` |
| POST | `/peers/connections/{connection_id}/connect` | `peers.connections.connect` |
| POST | `/peers/connections/{connection_id}/disconnect` | `peers.connections.disconnect` |
| POST | `/peers/invites` | `peers.invites.create` |
| GET | `/peers/invites` | `peers.invites.list` |
| POST | `/peers/invites/accept` | `peers.invites.accept` |
| POST | `/peers/invites/decline` | `peers.invites.decline` |
| POST | `/peers/invites/{invite_id}/delivery` | `peers.invites.delivery` |
| GET | `/peers/invites/{invite_id}/link` | `peers.invites.link` |
| POST | `/peers/invites/open` | `peers.invites.open` |
| GET | `/peers/invites/opened` | `peers.invites.opened` |
| DELETE | `/peers/invites/{invite_id}` | `peers.invites.revoke` |
| GET | `/peers/requests` | `peers.requests.list` |
| POST | `/peers/requests/{relationship_generation_id}/confirm` | `peers.requests.confirm` |
| GET | `/peers/requests/{relationship_generation_id}/sas` | `peers.requests.sas` |
| POST | `/peers/requests/{relationship_generation_id}/sas/confirm` | `peers.requests.sas.confirm` |
| GET | `/peers/inbox` | `peers.inbox.list` |
| POST | `/peers/inbox/{delivery_id}/accept` | `peers.inbox.acceptById` |
| POST | `/peers/inbox/decline` | `peers.inbox.decline` |
| POST | `/peers/inbox/deliver` | `peers.inbox.deliver` |
| GET | `/peers/{muse_id}/rules` | `peers.rules.list` |
| DELETE | `/peers/{muse_id}/rules/{rule_id}` | `peers.rules.delete` |
| GET | `/peers/shared/{share_id}/target` | `peers.shared.target` |
| GET | `/peers/suggestions` | `peers.suggestions` |
| POST | `/peers/suggestions/search` | `peers.suggestions.search` |
| GET | `/peers/activity` | `peers.activity.list` |
| POST | `/peers/activity/{activity_id}/dismiss` | `peers.activity.dismiss` |
| GET | `/peers/{muse_id}/avatar/{sha256}` | `peers.avatar` |
| GET | `/peers/{muse_id}/photo/{sha256}` | `peers.photo` |
| GET | `/peers/{connection_id}/photo/{sha256}` | `peers.groupPicture` |
| PATCH | `/peers/{muse_id}` | `peers.update` |
| DELETE | `/peers/{muse_id}?…` | `peers.disconnect` |
| POST | `/peers/{muse_id}/reset_conversation` | `peers.reset_conversation` |
| POST | `/fs/write` | `peers.discretion.write` (registry entry aliases the fs path) |

Its UI namespaces ship with it: `route_connections`, `connections_people`,
`connections_conversation`, `connections_sharing_rules`, `connections_suggestions`,
`connections_space_shares`, `connections_shared_spaces`, `connections_feature_invite`,
`invite_dialog`, `invite_code_reveal`, `hatch.onboarding.access.connections_agreement`.
That is a top-level page (people, connection requests with **SAS verification**, sharing
rules, space shares, invite links) that 14.1 did not have, and that this client has no
surface for.

**Subscription, usage and wallet** grew a real surface: `settings_subscription`,
`settings_subscription_status`, `settings_subscription_additional_usage`, `settings_usage`,
`settings_wallet`; methods `subscriptions.upgrade`, `subscriptions.topup`,
`subscription.callback`, `subscription.redeem_complimentary`, `wallet.get/set/add_card`,
`wallet.checkout_info`, `payment_approval.create`; copy "No remaining usage", "You're out of
usage, so the call can't start", "Tapping Subscribe saves your payment information to
Meta Pay". 14.1's usage row said "no usage route, nothing to surface"; 15.1 shows the
surface, so the route must be found by probe rather than assumed absent.

Smaller new surfaces: Chrome-extension upsell (`endo_rollout:chrome_extension_upsell_*`,
three gate keys + "Get the Chrome extension"), home device/link claim
(`hatch_web:home_link_claim_enabled`, `home_device_help_url`, `settings_home_link`),
multi-login and work/school OIDC (`hatch_multi_login_support`, `hatch_login_provider_support`,
`hatch_work_oidc_authentication`), trusted-network and devices settings
(`settings_trusted_network*`, `settings_devices`), secure-storage catalog and 1Password
catalog settings panes, connector marketplace, podcasts (`route_podcasts`), and CVM reset /
replacement / upgrade gates.

Unchanged core (literal-substring counts, the same method the 14.1 page used): `chat.stream` 16,
`chat.cancel` 4, `chat.mark_seen` 5, `reactions.toggle` 4, `tasks.list` 13, `tasks.runs` 16,
`tasks.delete` 4, `goals.list` 10, `goals.get` 3, `goals.update` 3, `voice.dictation` 4,
`fs.write` 3, `fs.delete` 2, `memory.search` 2, `spaces.export_html` 2. `spaces.share` 23
(14.1: 21) and `connectors.list` 14 (14.1: 3+) grew.

The gate set moved 72 → 79; newly visible names include `enable_dictation_asr_streaming`
(the streaming dictation M3 already stages), `hatch_tasks_list_redesign`, `spaces_enabled`,
`hatch_multi_login_support`, `hatch_reset_vm`, `hatch_scheduled_task_usage`,
`cvm_hard_replacement_enabled`, `delete_svm_during_cvm_upgrade`, `chat_cache_warmup_enabled`,
`enable_meta_pay_on_hatch`, `hatch_wallet_preapproved_purchases`,
`hatch_browser_cookie_clear`, `hatch_public_rollout_united_kingdom`,
`hatch_macos_download_link_gating`, `presence_requires_recent_input`. (14.1's full gate list
is not committed, so "new" means "not named in the 14.1 page".)

## 4. Our client against 15.1

| 15.1 capability | Our client | Verdict |
|---|---|---|
| Chat, Threads, History, reactions, unread | shipped (matrix row 1) | parity |
| Tasks, runs, notices, Run now, delete | shipped (row 2) | parity |
| Feed, widgets, reactions, prompt edit | shipped (row 4) | parity |
| Library, spaces, export, share | shipped (rows 12–13) | parity |
| Ideas, Goals, Search, Settings | shipped (rows 6–7, 16, P9) | parity |
| Local host, Computer Control, in-app browser | shipped (rows 8–11, 17) | parity |
| **Connections (`peers.*`)** | none | **gap — new work** |
| **Subscription / usage / wallet** | `wallet.get` read in the Account pane only | **gap — no usage meter** |
| Calendar, Mail, Contacts, Notes | local connectors: CalDAV, IMAP/SMTP, CardDAV read, local notes | partial — no system Reminders, no contact writes |
| Reminders (EventKit) | local reminder runner only | gap — service-side reminders absent |
| Apple Events automation (Messages/Mail/Notes/inbox) | local tools are files-only; messaging unbuilt | boundary — macOS mechanism |
| Locked Use + CVM PIN | none | boundary/decision |
| Photos sync, CoreML/Vision media | none | boundary (service-side) |
| Dictation | single-shot `voice.dictation`, 30 s cap | partial — streaming gate now live in 15.1 |
| Screen capture (ScreenCaptureKit) | portal capture, 256 KiB result cap | boundary |
| Native login, passkeys, one-tap, multi-login | isolated-browser session jar | partial — multi-account unproven |
| Chrome extension, Meta Pay, shopping, maps, podcasts, developer platform | none | boundary — no desktop route evidence |
| Launch at login (ServiceManagement) | systemd user unit | parity (live reboot proof owed) |
| Crash reporting (Crashpad/MetricKit) | none | open |

## 5. Additional work, in order

**G1 — Connections (probed, Dec 6, 2026).** The registry already records every path (table
above), and a live read through the bridge's own Noise transport answered on this seat:

- `GET /peers/status` → **200**, `contract_version:1`, `availability:"disabled"`,
  `allowed_operations:[]`, `has_existing_state:false`. Every feature flag false except
  `peer_sidechats:true`; `connections_peer_fields:true`; `chat_pairing`,
  `invite_open`, `invite_inbox`, `invite_decline` false; presets `restricted`/`trusted`
  (capabilities `chat.send`, `chat.read_history`), `invite_presets:["restricted"]`; page
  limits 50/100.
- `GET /peers`, `/peers/connections`, `/peers/invites`, `/peers/requests`, `/peers/inbox`,
  `/peers/suggestions`, `/peers/activity` → **503** `peer_operation_unavailable`
  ("this peer operation is not available in the current runtime state") or
  `connections_unavailable` ("Connections are not enabled for this conversation").

Verdict: the account is not enabled for Connections, so no listing can be proven here yet.
**Shipped (Dec 6, 2026):** the status-backed Connections section — `peers.status` added to the
bridge's pinned route table (`muse-mcp` `7419708`; `scripts/setup-account-bridge.sh` pins it),
a `peers_status` adapter op that projects availability, features, presets and invite flags
without ever carrying the account's `muse_id`, `AccountClient::peers_status`, the
`connections.refresh` command (one GET on a worker thread; no link answers "no account link
in this app"), and the `connections` page in the shell's page list and drawer. The page
prints "Connections are not enabled for this account yet." with the runtime's own catalog and
says the listing reads answer 503 — never an error banner, never invented rows. Proven by the
bridge suite (262 tests), the Rust bin suite (357), the web bundle's tests (303 across 28
files) and a render of the built `app.html` with a stubbed channel showing the disabled
state. Nothing else ships until the service enables the account or a second seat answers. `peers.requests.sas`/`.sas.confirm`
remain a security ceremony when it does (SAS words shown to both sides, one press each, never
auto-confirmed); `connect`/`disconnect`/`rules.delete` stay unbuilt writes.

**Observation (bridge, not this repo).** The pinned CLI's Netscape cookie parser skips lines
starting with `#`, so it cannot read the app's own jar (`#HttpOnly_muse.ai … hatch_sess …`);
the probe stripped the `#HttpOnly_` prefix in a scratch copy. The app's own bridge path never
uses that parser, which is why it is unnoticed. Worth fixing upstream in `muse-mcp`.

**G2 — Usage (probed, Dec 6, 2026; boundary).** The registry's billing routes answer as
follows: `wallet.get` → 200 with `payment_methods` only (`stripe_link`, `shop_pay`, each with
its supported credential kinds and no usage fields); `wallet.checkout_info` → 400
`invalid_params` ("missing field `payment_method`"), a per-method checkout read, not usage;
`wallet.set`, `subscription.callback` and `subscription.redeem_complimentary` are writes with
bodies recorded nowhere. **No gateway route returns usage.** 15.1's Usage screen reads
`hasActiveSubscription` and `usage.percentUsed` through the embedded web app's Abra GraphQL
layer (`abra_sess`/`abra_csrf` cookies, the `hatch.abra.graphql` surface), which this client's
session does not carry and whose persisted-query ids are unrecorded. Verdict: no usage meter
ships; the row stays a recorded boundary until the Abra document shape is recorded — that is
a separate authentication surface, not a gateway probe.

**G3 — Contact update (crate half landed, Dec 6, 2026).** Scoping note: EventKit's reminder
role is the macOS *system* Reminders store, which this tree already mirrors with its own
reminder store and runner, so the real connector gap is contacts, which ship read-only.
`muse-contacts` now stages and approves an edit: `queue_edit`/`approve_edit` re-hash the staged
fields, GET the card as it is now, rewrite only `FN`/`ORG` while preserving every other line
(`N`, `EMAIL*`, `TEL*`, `NOTE`, unknown properties), and send exactly one `PUT` with `If-Match`
on the ETag that read carried (or `*` when the server sent none), refusing `412` as `Changed`
rather than overwriting. No retries; a PUT transport failure is `Uncertain`. Proven by three
loopback tests (the If-Match header and preserved fields; a moved card refused with the handle
spent; invalid href/name refused before the wire). **Remaining:** the app layer —
`contacts.edit`/`contacts.edit_confirm` commands, the in-memory sheet, the edit form in the
React detail pane, and their command/DOM tests. **App half landed (Dec 6, 2026):** `contacts.edit`
stages the two fields in memory (one staged edit at a time; restaging drops the old handle),
`contacts.edit_confirm` approves on a worker (one `If-Match` PUT, then the books are read
again), the held state carries `stagedEdit`/`edited`/`editError` with their own sentence lines,
and the React detail pane shows the prefilled name/organization fields with **Stage edit** /
**Save edit**. Proven by the command layer refusing an unlinked edit and an empty approval
before any worker, and by the page test staging locally then confirming the approving press
(304 web tests across 28 files). Only the React window carries the form — the GTK renderer is
in retirement and ships no new page for this.

**G4 — Dictation streaming (probed, Dec 6, 2026; blocked-external).** The 15.1 chunk
`voyagerDictationClient` records most of the protocol: the endpoint is
`wss://shortwave.meta.ai/voyager/v1/asr/duplex?sessionId=<client uuid>`, `PCM_16KHZ`, 32 ms
chunks with a 3000-chunk budget, the terminator `{"endStream":{}}`, transcript frames
`{transcript:{transcript, audioProcessedMs, tokens, final}}`, and the server notices
`ingress_below_real_time`, `no_ingress_activity`, `audio_backlog_too_large`. The **first
message's authorization object is truncated in the shipped bundle** (`{mode:"DEFAULT",
authorization:{acces…`), so its exact shape is unrecorded. Live probes: the socket opens with
no authentication at all, and every first frame justifiable from the recorded text (empty
JSON, `format`, `format+sample_rate_hz`, `mode+authorization` with
`access_token`/`accessToken`/`token`/`Bearer …`, and raw PCM) is refused
`invalid_request_error` "Bad request" carrying a **server-assigned** session id, so the query
session id was not the missing piece either. Streaming stays unbuilt; single-shot
`voice.dictation` remains the shipped path. The exit probe needs a seat that can capture the
Mac app's full handshake (a local proxy), not more blind frames.

**G5 — Small handoffs (landed, Dec 6, 2026).** `handoff.extension` opens
`https://muse.ai/chrome-extension` — the path 15.1 opens — in the reader's browser, and
`handoff.invite` takes a pasted code, drops surrounding whitespace and a pasted
`muse.ai/invite/…` prefix, refuses anything outside `[A-Za-z0-9_-]{1,64}` naming the rule it
broke, and opens `https://muse.ai/invite/<code>`. Neither installs, signs in, stores, or
sends anything: the reply is the address plus the app's own sentence, carried in the settings
snapshot so the page prints one string. The Settings page paints them in the General pane
(the extension row 15.1 advertises) and the Account pane (invites). Tests: code validation and
reply shapes in the module, the command wiring including a refused paste that answers with no
URL, and both page presses (306 web tests across 28 files, 363 Rust bin tests). The GTK
renderer, in retirement, gets no new rows.

**G6 — Locked Use / CVM PIN (decided, Dec 6, 2026).** Recorded as a macOS boundary: the Mac
rewrites the login authorization chain and the screensaver policy through a privileged
plug-in, and a Linux analog (PAM module, greeter lock, kiosk session) is a product decision
with its own security review, not a client feature. The read side has routes (`spaces.cvm.*`,
`pin.*`, `messenger.pin_status`), so a Settings pane could show state later if the owner asks
for one; no native lock is built or proposed here.

**G7 — New boundaries recorded (Dec 6, 2026).** `docs/feature-parity.md` now files them in
“The 15.1 boundaries”: Locked Use/CVM PIN, Apple Events automation, Photos sync,
ScreenCaptureKit capture, Meta Pay, shopping and try-on, maps, podcasts and the developer
platform, each with its registry evidence and a verdict — boundaries where the 471-method
table has nothing, blocked-external where the shapes are unprobed (shopping), and already
implemented where the reads are reachable (podcasts).

**G8 — Native-parity debts.** **Native Wayland is proven** (Dec 6, 2026) on the shell window:
launched with no `DISPLAY` and no `GDK_BACKEND`, it painted the account, the rail, the history
and the conversation, and `xlsclients` listed nothing — no XWayland client at all. The bundle
had been forcing XWayland itself: linuxdeploy's AppRun hook exports `GDK_BACKEND=x11` ("Crash
with Wayland backend on Wayland"), and `scripts/build-appimage.sh` now replaces that line and
fails the build if it comes back. The GTK renderer is retired with it: `MUSE_SHELL=gtk` is
refused by name, a missing window binary exits with its sentence, a window that dies before
answering quits instead of presenting GTK, and the native-window fallback closure is gone
(`main.rs`, `web_shell.rs`). The AT-SPI live read was then re-heard on the shell window
(Dec 7, 2026) after fixing the probe itself: it matched the desktop's top-level nodes only, so
the window's title (which lives on a frame inside the application node) was never matched, and
it walked with an iterator that stopped at the first node. Matching frames and indexing
children, `scripts/at-spi-probe.py` printed the window's own tree — `frame Unofficial Muse for
Linux` → `document web Muse` → `landmark Pages` with every rail page, `landmark Drawer` with
its search entry, history rows and page list, and the conversation's `Attach images`,
`Dictate`, `Message`, `Thinking mode`, `Send` and `Approvals` controls — 51 named lines, exit
0. Still owed: the systemd unit's reboot proof; deleting the GTK modules themselves is the
next phase (see the parity matrix).

Ordering is unchanged: existence proof before breadth, policy before capability, one route
probe per phase first.

## 6. Unknowns

- No macOS analyzers here: entitlements, signing identity and ObjC class inventory for
  Locked Use are unknown beyond load commands and strings.
- The 15.1 registry is captured (471 methods, `methods-15.1.json` kept out of the tree per
  the protocol-table rule); what remains unknown is **enablement**, not shape: this account's
  Connections runtime answers `availability:"disabled"`, so listing/write behaviour is
  unobserved.
- Usage is not a gateway route at all: the screen's numbers ride Abra GraphQL
  (`abra_sess`/`abra_csrf`), whose API uses the `hatch.abra.graphql` surface and whose
  persisted-query ids are unrecorded here.
- i18n keys are hashes; 9,682 counts leaves, not sentences.
- The `hatchReleaseNotes` directory is empty in this artifact, so no first-party changelog
  corroborates the delta.
