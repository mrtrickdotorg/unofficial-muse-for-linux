# Endo 16.0 recon — frozen reference and our first Shared Agents read

Recon date: Dec 11, 2026. This page freezes the Muse-for-Mac **16.0** reference artifact and
records what it changes for this client. The acceptance contract stays [the full-port
goal](full-port-goal.md); row-level state stays [the feature matrix](feature-parity.md);
ordering stays [the roadmap](mac-parity-roadmap.md).

The artifact was read statically on Linux: the DMG was extracted unprivileged with `7zz` and
inspected with REA 7.1. No macOS analyzer ran, no app was executed, and no live account probe
was made for this version.

## 1. Reference artifact (frozen)

- File: `Muse-16.0.dmg`, 111,696,393 bytes, `sha256
  45e0ec64bf48703a226fd69bebc76f221e19004248effb2959a4d0a2d4bac230` (locally computed).
  Payload `Muse Installer/Muse.app`; 68 `Resources` entries, 54 locale entries, 415 app-bundle
  nodes (REA inventory), universal Mach-O.
- Identity: `com.meta.endo` "Muse", `CFBundleShortVersionString` 16.0,
  `CFBundleVersion` 1136887026, `LSMinimumSystemVersion` 15.0, SDK `macosx27.0`.
  Sparkle 2.10.0 (2064) unchanged. The production appcast
  (`https://www.facebook.com/endo/release/appcast.xml?channel=production`) names
  `16.0` / `1136887026`, dated Dec 10, 2026 — the build this page describes.
- Binaries: `MacOS/Muse` 180,488,928 B (x86_64 slice 98,034,736 + arm64 slice 82,430,688),
  plus `EndoCrashpadHandler`, `EndoLockedUseGuardian` (803,440 B) and
  `EndoLockedUseInstaller` (278,352 B), with the
  `PlugIns/EndoLockedUseAuthorization.bundle` still present.
- Web layer: `Resources/hatch/index.html` 45,815,385 B (15.1: 44,686,266 B),
  `hatch/metaconfig.json` 7,584 B with **85 client-parameter entries** (15.1: 79).
  `hatchReleaseNotes/` ships empty again, so no first-party changelog corroborates the delta.

### REA evidence

- Container inventory: `inspect_artifact` over the extracted bundle —
  `ev_43f7f3a73326483d3cbf745af1e47268eec198b0fb9bf19a3a38e93fbd4b6202`
  (415 nodes / 426 occurrences / 417 edges, no integrity contradictions).
- Native linkage: `trace_dylib_resolution` on `MacOS/Muse` —
  `ev_bda852a31a1a73f6079d88847e6a855b3b5c4b4cdbbc6b42a5c7dc5a8824f92f`
  (180 edges, 0 findings, both slices parsed).
- ARM64 function starts: `inspect_macho_function_starts` —
  `ev_06d9a123d7578007c803a692bd24723b6ac9f2b9e0b6c80168a013905d7b216b`
  (function-starts table present at `dataoff` 73,647,632, 628,888 bytes).
- `inspect_macho` and the other native-macOS analyzers stay unavailable off macOS
  (`capability_unavailable`), so entitlements and signing remain unread.

## 2. Registry delta against the pinned route table

The pinned bridge table is `muse-mcp` `7419708` (259 routes). The 16.0 registry was extracted
with the same brace-aware parser the 14.1 page used:

- **483 distinct methods** in 16.0 (15.1 page: 471).
- **257 of 259 pinned routes are present** with an unchanged verb — **0 verb changes**.
- **2 pin names are absent**, the same two rename candidates 15.1 recorded: `feed.ingest`
  and `feed.unit.share`.
- **1 path change**, also the same one: `connectors.accounts_link` carries
  `?capabilities={capabilities}`.
- **226 methods are new against the pin**, led by `peers` (40), `email` (19), `voice` (17),
  `spaces` (15), `peerSpaces` (14), `connectors` (11), `browser_task` (8), `browser` (8),
  `muse_games` (6), `meetings` (5), `artifacts` (5), `wallet` (4), `sharing` (4),
  `travelers` (4), `egress` (4).

The full extracted table stays out of the tree (protocol tables are not vendored); the numbers
above are the diff this page reports.

### Shared Agents was already in the pin

All fifteen `shared_agents.*` routes (`list`, `capabilities`, `detail`, `definition`,
`definition.update`, `identity.update`, `state.update`, `create`, `delete`,
`shares.list/create/conversation/revoke`, `remote.open`, `remote.send`) are **present in the
pinned table**, so the 16.0 work is a client surface, not a protocol addition.

Shipped Dec 11, 2026: bridge op `shared_agents` reads `shared_agents.capabilities` then
`shared_agents.list`; a 404 or `supported: false` answers `supported: false` instead of an
error; rows are bounded to 25 and projected without `chat_session_id` or revision counters.
The app wires `shared_agents.refresh` on a worker thread, a `Shared Agents` page in the
drawer, and a page that paints name, description and state, says "does not offer Shared
Agents yet" when the surface is absent, and offers no create, edit or share press.
**Scope review, shipped the same day:** `shared_agents.definition` reads one agent's
instructions and its scope items (kind, mode, name, summary, capped at 50) through
`shared_agent_definition`; the id is validated as `[A-Za-z0-9_-]{1,64}` on both sides and
travels as `agent_id`, because the channel owns `id`. That is the review the write flow needs,
read-only.
**Shares, also read-only:** `shared_agents.shares` reads one agent's share list (handle, state
`pending|active|revoked`, created time) plus `definition_locked`, `can_create_share` and
`has_more`; the page prints them under the row that asked. Creating or revoking a share still
needs the consent screen, so those stay unbuilt.

### Meetings and Games: the pin advanced

`muse-mcp` moved from `7419708` to **`7794a4e`**, which adds all eleven 16.0
`meetings.*` / `muse_games.*` routes to the pinned table (the five meeting routes, the six
games routes, including the two binary host-link routes this client does not call). The app's
gate reads the same commit, so a fresh install and CI name one pin.

Shipped against it, read-only and on purpose:

- **Meeting transcript.** `chat.transcript` (bridge op `meeting_transcript`,
  `GET /api/meetings/{chat_id}/transcript`) reads one conversation's transcript when the reader
  presses **Transcript** in Chat; 404 is "this conversation has no meeting transcript", not an
  error. Lines are the Mac client's own shape (cursor, kind `speech|joined|left`, speaker,
  text for speech, `at_s`), capped at 200, and the panel closes on the next press.
- **Games host status.** `games.host_status` (bridge op `games_host_status`,
  `GET /api/game/host/status`) reads the host state once for the Settings **Games** pane and
  prints `Games host: ready|starting|unavailable`. A 404 is `unavailable`; the host token the
  service may return never crosses the bridge. The games *surface* (host link, invites,
  playing) stays unbuilt: those routes stream binary frames for the web game, which this
  client has no window for.

## 3. Native delta against 15.1

Newly visible in the 16.0 linkage set against the 15.1 page's framework list: `CallKit`,
`CoreML`, `Vision`, `NetworkExtension`, `CoreWLAN`, `VideoToolbox` and `AVFAudio`, alongside
the 15.1 arrivals (`EventKit`, `Contacts`, `Photos`, `Speech`, `LocalAuthentication`,
`ScreenCaptureKit`, `ServiceManagement`, `PDFKit`, `ImageIO`, `CryptoKit`, `MetricKit`,
`OSLog`, Metal family). Info.plist keeps the 15.1 permission surface (Apple Events, full
Calendar and Reminders access, Contacts read/update, Photos, Speech, Location, microphone,
camera, Desktop/Documents/Downloads) and `SUFeedURL`.

Locked Use is unchanged in shape: the guardian and installer helpers, the authorization
plug-in, and the CVM PIN screen chunk are all still shipped. It stays a macOS boundary for
this client; the read routes (`spaces.cvm.*`, `pin.*`, `messenger.pin_status`) remain the only
reachable part.

## 4. Our client against 16.0

| 16.0 capability | Our client | Verdict |
|---|---|---|
| Shared Agents (catalog) | read-only page shipped Dec 11, 2026 | **parity on the read**, creation/sharing unbuilt |
| Meetings (transcript, ask, wrap-up, leave) | none | gap — blocked on the route pin |
| Muse Games | none | boundary for now — route pin, no menu surface mirrored |
| Usage purchase (`HatchBuyAdditionalUsagePage`) | wallet metadata only | boundary — usage is Abra GraphQL, unchanged from 15.1 |
| Connections (`peers.*`) | status-backed page (Dec 6) | partial — enabling depends on the account |
| Chat, Threads, Feed, Tasks, Library, Search, Memory, Ideas, Goals | shipped | not re-certified against 16.0 in this pass |
| Calendar, Mail, Contacts, Notes, local host, browser | shipped locally | unchanged by this artifact |
| Photos sync, Apple Events automation, Locked Use, ScreenCaptureKit | local connectors and portals only | boundaries (macOS mechanisms) |

## 5. Unknowns

- No enablement evidence: the artifact shows what the client ships, not what an account may
  use. Shared Agents' `supported` answer comes from the service at run time.
- No macOS analyzers here: entitlements, signing identity and the Locked Use class inventory
  remain unknown beyond load commands and strings.
- The 16.0 registry is captured but not vendored; the delta above is a diff, not a stored
  table. Advance the pin before any Meetings or Games work.
