# Endo 17.1 recon — what the current Mac app has that we do not, and what in ours is waste

Recon date: Dec 16, 2026, at `bea343d`. The production appcast now names **17.1** (build
1140073630, dated Dec 15, 2026), one minor ahead of the frozen [16.0 page](endo-16.0-recon.md).
Read statically on Linux with REA 8 (session target `Muse-17.1.dmg`) plus `7zz` 25.01 for the DMG
payload, because REA's DMG child inventory needs a native macOS adapter (its own limitation line).
No macOS analyzer ran, no app was executed, no live account probe was made.

## 1. Reference artifact (frozen)

- File: `Muse-17.1.dmg`, 114,108,929 bytes (matches the appcast `length`), sha256
  `cd4cf31c2ec5f91d113e85fea2e4511d72a654dfc5f6921df44f6322db549770`.
- Payload `Muse Installer/Muse.app`, 318 files / 115 folders (285 MB extracted).
- Identity: `com.meta.endo`, `CFBundleShortVersionString` **17.1**, `CFBundleVersion`
  **1140073630**, `LSMinimumSystemVersion` 15.0. `MacOS/Muse` 183,855,536 B.
- **Info.plist observation:** 17.1 ships **without `CFBundleExecutable`** (plistlib read and a
  plain byte grep of the raw plist both find no key). REA's `open_binary` refuses the bundle with
  exactly that reason. `CFBundleName` is `Muse` and `MacOS/Muse` is the executable, so Launch
  Services may still resolve it by name — not verified on macOS. 16.0 opened fine, so this is a
  17.1 packaging change (or packaging defect).
- Web layer: `Resources/hatch/index.html` **46,942,232 B** (16.0: 45,815,385),
  `hatch/metaconfig.json` 7,850 B with **88 `clientParameters` entries** (16.0: 85, 15.1: 79).
  Keys are opaque 8-hex ids, not names.
- Voice assets are still first-class: `HatchVoiceConnectEarcon.opus`,
  `HatchVoiceDisconnectEarcon.opus`, `HatchMicOff.m4a`, `HatchMicOn.m4a`,
  `Resources/PhoneNumberMetadata.json` (365,885 B).

### REA evidence

- `inspect_artifact` on the DMG: `ev_ccc8732ee333643b86fdec19c0aa23ac0dc3f57ed42beeeed22940e2e223c848`
  — root hash only; its limitation line says child inventory needs a macOS adapter, which is why
  the payload was extracted with `7zz` (same route as the 16.0 page).
- `inspect_rust_binary` on our shipped `muse` (`679e58a` AppImage):
  `ev_323a7161641f5d9e85baa1ce75757cbefe1e2820e94c57e57113ed133d3de2df` — **no `.dep-v0`
  section**, so REA cannot enumerate our crates from the artifact.
- `inspect_rust_binary` on our `muse-window`:
  `ev_dcdc21dcffa9535bf762cb49bffb0ea059a6f74b59a33411424ce299723a7452` — likewise none.

## 2. Registry delta

Extracted with a brace-aware parser over `hatch/index.html` (`method:\`…\`,httpMethod:\`…\`,path:\`…\``):

- **486 distinct methods** in 17.1 (16.0: 483 → **+3**; 15.1: 471).
- Pinned table `7794a4e`: 270 routes / 270 distinct names. **268 shared** with 17.1.
- **218 registry methods not in the pin** (16.0 page: 226 against the 259-route pin; 226 − 11
  pin additions + 3 new = 218, consistent).
- **2 pin names absent from 17.1**, unchanged since 15.1: `feed.ingest`, `feed.unit.share`
  (rename candidates).
- Which 3 methods are new in 17.1 vs 16.0 is **unknown**: the 16.0 table is not stored and its
  appcast URL is gone. They are inside the 218.

## 3. What we are missing (17.1 has, our client/pin does not)

Counts are methods not in our pin; namespaces marked *absent* have nothing in the pin at all.

| Area | Missing | Reachable in our client? | Notes |
|---|---|---|---|
| **peers** | 40 | only `peers.status` | connections connect/disconnect/list/get/share, invites create/accept/decline/revoke/link/open, requests list/confirm/sas, inbox list/accept/decline/deliver, rules list/delete, activity list/ignore/dismiss, suggestions, discretion, avatar/photo/groupPicture, reset_conversation |
| **email** | 19 | absent | full mailbox lifecycle: mailbox create/get/update/delete/setup, address_availability, messages get/delete, threads list/get, attachment get, owners/challenges, settings |
| **voice** | 17 | absent | calls join/start/end already pinned (unused UI); missing: s2s prompts & selection, companion models, custom voices list/rename/delete, active_voice.save, catalog/filters, announcement, mic_status, speak, calls.appearance, calls.media_endpoint, calls.user_speech, avatar_video.prepare |
| **spaces** | 15 | partial page | audience get/set, glyph, rename, owned.delete, share, share.settings get/save, share.template publish/tables/withdraw, sharing.settings, side_chat get/set, templates.card |
| **peerSpaces** | 14 | absent | collaborators get/set, document, post, share/unshare, members, invited.get, sharedWithMe.list, shares.list, accessRequest, asset, export_html, get |
| **connectors** | 11 | partial | connect, reconnect, accounts_reconnect, accounts_link_with_callback_client, scope_status, homepage, webhooks + webhook setup start/cancel/retry/registration |
| **browser / browser_task** | 8 + 8 | partial | lease, cookies.clear, debug_access, local_testing get/set, lease_overrides get/set/release; clipboard copy/paste/readiness, viewer, takeover_attempt, refresh_environment, lease_info, end_and_release |
| **muse_games** | 6 pinned, 1 used | host_status only | cover, invite_state, playing, host_link send/poll |
| **meetings** | 5 pinned, read-only | transcript read | ask/post/leave/wrap_up writes unbuilt |
| **wallet** | 6 | metadata only | checkout_info, payment_verification start/callback, preference get/set, saved_address.get |
| **sharing** | 5 | absent | attempt, eligibility, prepare, publish, seal |
| **egress** | 4 | absent | approval editable_message/edit_message, permissions.scoped get/update |
| **artifacts** | 5 | partial | slides.rebuild, save, placement.set, participation get/update |
| **travelers / appointments / hotels** | 4 + 3 + 3 | absent | travel verticals |
| **computer** | 3 | absent | context, preview, subscribe (computer-use surface) |
| **tasks** | 3 | list/runs only | pause, resume, run |
| **saved** | 3 | absent | default_save, default_status, item_delete |
| other | 25 | — | avatar(2), announcements(2), appeals(2), bug_report_logs(2), phone_call(2), rv_migration(2), ssh(2), search debug overrides(2), fs.raw/thumbnail(2), navigation tab order(2), credentials capture.update/external_provider(3), api(3), ads, chats, dyi, experiences, github, home_link_bug_reports, link_preview, peerGoals, professional_consent, vm_migrations, wallet-adjacent, chat.delete_message, goals.reorder |

Ranked by user-visible weight on the Mac app: **voice** (calls/dictation/s2s), **peers +
peerSpaces** (agent sharing/collaboration), **email**, **connectors reconnect/webhooks**,
**browser automation leases/clipboard**, **games + meeting writes** on routes we already pin.

## 4. What in ours is waste — measured on the shipped `679e58a` AppImage

Fetched from the release feed (131,152,376 B), extracted: 405 MB, `usr/lib` 375 MB (152 ELF libs,
369.8 MB).

**A. 134.4 MB of shared libraries our binaries cannot reach — the retired WebKit 6.0 stack.**

- Dynamic `DT_NEEDED` read directly from the binaries: `muse` needs only
  `libgio-2.0`, `libglib-2.0` (+6 base); `muse-reminder-runner` likewise. `muse-window` needs 15,
  including `libwebkit2gtk-4.1.so.0`, `libjavascriptcoregtk-4.1.so.0`, `libgtk-3.so.0`,
  `libsoup-3.0.so.0`. **Nothing references `libwebkitgtk-6.0.so.4` or `libgtk-4.so.1`.**
- Transitive closure from the 6.0 roots leaves **11 libs / 134.4 MB** in no live closure:
  `libwebkitgtk-6.0.so.4` 89.8 MB, `libjavascriptcoregtk-6.0.so.1` 31.0 MB, `libgtk-4.so.1`
  11.5 MB, plus `libtiff`, `libLerc`, `libvulkan`, `libcairo-script-interpreter`, `libgraphene`,
  `liblzo2`, `libdeflate`, `libjbig`. That is **36% of the lib payload**.
- Cause is explicit, not incidental: `scripts/build-appimage.sh` *requires* both helper trees
  (`/usr/lib/*/webkitgtk-6.0` and `/usr/lib/*/webkit2gtk-4.1`) and fails if either is missing;
  `apps/muse/src/bundled_webkit.rs` lists both as required bundle assets and stages both at run
  time; `scripts/test_webkit_packaging.py` guards it. Retiring the 6.0 half (script + staging
  list + test) is the single biggest size win available.


**A addressed (Dec 16, 2026).** The WebKit 6.0 half is retired: `bundled_webkit.rs`
validates only the window's 4.1 tree, the worker probe watches `GTK41`, and
`build-appimage.sh` stages only `webkit2gtk-4.1` with `DEPLOY_GTK_VERSION=3`;
`patch-webkit-path.py`, its test, the CI/container apt lists and the docs follow.
A local dev-box build of this tree (Ubuntu 24.04, same builder family as CI)
produced an **86,206,968 B** AppImage against the shipped `679e58a` release's
**131,152,376 B** — **-44,945,408 B (-34.3%)**. The AppDir's `usr/lib` holds no
`webkitgtk-6.0`, `javascriptcoregtk-6.0` or `libgtk-4` library and its lib
bytes are 237.1 MB against 369.8 MB. Under `xvfb-run` the bundle reached
"window built at 124ms" and "shell window signaled ready" with no helper-probe
failure. (appimagetool was run with `-n` locally because this dev box has
`appstreamcli`, which CI's builder image does not install; the AppStream files
themselves are unchanged.)

**B. 7.0 MB of symbol tables shipped.** `muse` carries 3.1 MB `.symtab`+`.strtab` (of 14.0 MB)
and `muse-window` 3.9 MB (of 11.1 MB); no `.debug_*` sections, so a plain `strip = true` in the
release profile removes all of it without losing debug info that is not there.

**B addressed (Dec 16, 2026).** The root workspace and `apps/muse-window` release
profiles now set `strip = true`. On the rebuilt AppImage the three installed binaries
fall from 14,680,896 → 11,478,880 B (`muse`), 632,848 → 480,640 B
(`muse-reminder-runner`) and 11,648,496 → 7,579,896 B (`muse-window`), a total
**7,422,824 B** of binary weight removed; `readelf -S` confirms no `.symtab`, `.strtab`
or `.debug_*` sections remain. The packaged AppImage is **85,400,056 B** against the
`1a8697f` build's **86,206,968 B** — **-806,912 B (-0.94%)**: the symbol strings
compressed well in the image, so the artifact delta is smaller than the raw binary delta
even though the shipped binaries lost 7.4 MB. Under `xvfb-run` the new bundle reached
"window built at 120ms" and "shell window signaled ready" with a throwaway config.

**C. No dependency metadata for audits.** Both binaries lack `.dep-v0` (REA above), so the
supply-chain question "what crates are in this AppImage" cannot be answered from the artifact.
`cargo auditable build` (or the `cargo-auditable` wrapper) in the release job fixes that and
makes `inspect_rust_binary` list crates.

**C addressed (Dec 16, 2026).** The builder image pins `cargo-auditable` 0.7.8, and both
`scripts/build-appimage.sh` and `scripts/repack-appimage.sh` build the three release
binaries with `cargo auditable build`. The rebuilt AppImage's binaries each carry a
`.dep-v0` section (2,464 B in `muse`, 750 B in `muse-reminder-runner`, 4,235 B in
`muse-window`) that decompresses to the expected 165, 45 and 285 crate records; the
dependency payload costs about 7.4 KB in total and survives the strip step.

**D. Account reads are serialised.** Signed-in log from the 16.0 run: connectors 501 ms,
games 700 ms, shared_agents 1302 ms, connections 1803 ms, activity 2304 ms — answers arrive
roughly one after another, so independent worker reads queue. Starting the independent refreshes
together (or answering from the previous snapshot while one worker refreshes) shortens first paint
after sign-in by about the same factor.

**D addressed (Dec 16, 2026).** `muse_account_host.py` now spreads read-only panel fills over a
pool of four held connections (`READ_POOL_SIZE`), choosing the least-loaded one under a rotating
tie-break; `activity_log` stays on `control`, so the five independent first-pass reads occupy five
connections at once. The production host starts the pool with `warm_reads=True`, opening its
connections in background threads alongside the first `connect` rather than on the first page
open. Live signed-in `scripts/shell-probe.py` run: `connectors` 1,403 ms, `shared_agents` 58 ms,
`games_host_status` 60 ms, `peers_status` 124 ms and `activity_log` 404 ms all began within 2 ms
of each other on `read0`–`read3` and `control`; that five-read pass took the slowest read's
1,403 ms instead of their 2,049 ms sum. Two new host tests assert the five overlap on distinct
connections and that a warmed pool serves a read without opening another connection.

**D measured (Dec 17, 2026).** Added opt-in `--no-warm-reads` to the host CLI for the
comparison (the default stays `warm_reads=True`). Two alternating fresh-host runs with
`shell-probe.py` as the window gave the exact same five first reads starting within 3 ms:
warm walls 749 ms and 768 ms, cold walls 1,741 ms and 1,725 ms; serial sums 1,383/1,197 ms
warm versus 3,151/3,284 ms cold. On cold starts one or two reads that landed on a freshly
opened pool lane paid a roughly 1.0-1.4 s connection setup (`connectors` 1,740/1,725 ms,
`peers_status` 1,081 ms, `shared_agents` 1,229 ms); warmed lanes kept the side panels at
56-126 ms. The warmed read pool cuts this first-paint panel wall by about 1.0 s (57-58%)
on this connection sample.

**E. Already good, keep.** Embedded page 314 KB vs Mac 46.9 MB; cold-start shell launch
0.5–1.3 ms; snapshots 12–500 µs; local-only artifacts need no network.

## 5. Unknowns

- Enablement is not evidence: the artifact shows what ships, not what an account may use.
- The 3 new 17.1 methods cannot be named without a 16.0 table.
- 17.1 app-bundle inventory through REA was not obtained (missing `CFBundleExecutable`); the
  numbers here come from `7zz` listing plus direct file reads.
- No macOS analyzer ran: entitlements/signing unchanged in method, unread in fact.
