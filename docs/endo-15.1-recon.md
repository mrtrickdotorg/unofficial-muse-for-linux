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

The 14.1 bundle embedded its method registry (`{method,httpMethod,path,…}`, 444 entries).
**15.1 no longer ships paths or verbs**: `httpMethod` appears 8× as runtime field handling
only, and no registry array survives. Route evidence is therefore call-site literals:
`sendRequest(\`<name>\`)` yields 123 distinct methods / 149 calls (a literal scan; names built
dynamically would be missed).

**The one entirely new route family is `peers.*` — 37 literals, a "Connections" product:**

`peers.list`, `peers.status`, `peers.update`, `peers.avatar`, `peers.photo`,
`peers.connections.{list,get,connect,disconnect,related,resources}`,
`peers.invites.{create,accept,decline,delivery,link,list,open,opened,revoke}`,
`peers.requests.{list,confirm,sas,sas.confirm}`, `peers.inbox.{list,decline,deliver}`,
`peers.rules.{list,delete}`, `peers.shared.target`, `peers.suggestions`(+`.search`),
`peers.activity.{list,dismiss}`, `peers.discretion.write`, `peers.disconnect`,
`peers.reset_conversation`.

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

**G1 — Connections page (the one new product, and the biggest).** Probe one read
(`peers.list` or `peers.status`) through the bridge's `raw` escape hatch to record paths and
params; the pin's 258-route table has no `peers.*`. Only then build: people list, invite
create/accept/revoke, inbox and requests, sharing rules, space shares, suggestions. Treat
`peers.requests.sas`/`.sas.confirm` as a security ceremony (SAS words shown to both sides,
one press each, never auto-confirmed); `connect`/`disconnect`/`rules.delete` are writes —
one press, one write, state proven by re-read. Gate: a read listing answered live; no write
ships before its shape is recorded.

**G2 — Subscription and usage.** Probe the usage read (the copy exists, the method literal
does not). If it answers, add the Settings usage meter and the "out of usage" sentence; keep
checkout in the browser (Meta Pay's terms forbid embedding) and keep `wallet.get` as the
read. Gate: a live read paints remaining usage; no payment field crosses the bridge.

**G3 — Reminders and contact writes.** EventKit's roles map to open standards we already
speak: CalDAV `VTODO` for system reminders, CardDAV `PUT` for contact edits. Both are
buildable without new service shapes, behind the existing armed-press rule. Gate: a created
reminder and an edited contact survive a re-read.

**G4 — Dictation streaming (existing M3).** 15.1 ships
`hatch_web:enable_dictation_asr_streaming` and the duplex endpoint; the staged blocker is
the wss auth handshake, not the UI. Probe it once with a live session and a mic; upgrade
`voice.rs` only if the shape records.

**G5 — Small handoffs.** Chrome-extension upsell and invite redemption are link-outs with
local copy, no wire write; they belong with the Freebuff-style handoff already shipped.

**G6 — Locked Use / CVM PIN decision.** Record as a macOS boundary unless the owner wants a
Linux analog: the Mac modifies the login authorization chain and the screensaver policy
through a privileged plug-in. A Linux equivalent (PAM module, greeter lock, kiosk session)
is a product decision with its own security review, not a client feature. If CVM PIN
recovery has a service route, its *read* can ride a settings pane without any native lock.

**G7 — Record the new boundaries in the matrix.** Apple Events automation, Photos sync,
ScreenCaptureKit capture, Meta Pay, shopping/try-on, maps, podcasts and the developer
platform all lack desktop route evidence; they stay labelled, not built.

**G8 — Close the existing native-parity debts.** The systemd unit's reboot proof, the AT-SPI
live read, and native Wayland remain owed from M4/M6; 15.1 adds nothing there.

Ordering is unchanged: existence proof before breadth, policy before capability, one route
probe per phase first.

## 6. Unknowns

- No macOS analyzers here: entitlements, signing identity and ObjC class inventory for
  Locked Use are unknown beyond load commands and strings.
- 15.1 removes paths/verbs from the bundle, so `peers.*` and usage paths are unrecorded until
  a probe answers; literal counts cannot prove a route absent.
- i18n keys are hashes; 9,682 counts leaves, not sentences.
- The `hatchReleaseNotes` directory is empty in this artifact, so no first-party changelog
  corroborates the delta.
