# 16.0 parity review — what is built, what a seat can prove, and what is blocked

Review date: Dec 12, 2026. Reference: [16.0 recon](endo-16.0-recon.md) over the frozen
`Muse-16.0.dmg`; acceptance contract [full-port goal](full-port-goal.md); row-level state
[feature matrix](feature-parity.md).

This is a verification pass, not a new recon: the reference artifact was already frozen, so
the question here is what our client actually does against that inventory, and what could be
exercised on this seat today.

## 1. Offline gates (all green at this review's HEAD)

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo test --workspace --locked` | every suite passed; the `muse` bin alone runs **322** tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `tsc --noEmit` | clean |
| `vitest run` | **319** tests in 29 files |
| `python3 -m unittest discover -s scripts/tests` | **275** tests in 23 s |

## 2. Command layer, walked live (no display, no WebKit)

`scripts/shell-probe.py` stands in for the Tauri window over the same one-line-JSON pipe the
real window uses, so the app's own dispatcher answers every page question. All **27** read
commands answered; none were unknown:

`shell signin firstrun chat history threads tasks upcoming library feed ideas goals search
memory settings connectors connections shared_agents contacts notes calendar mail activity
desktop providers localhost games.host_status`

The shell answered **22 pages**: chat, threads, tasks, upcoming, library, feed, browser,
search, memory, activity, connectors, calendar, mail, contacts, notes, ideas, goals,
connections, shared_agents, computer, settings, localhost.

## 3. The blocker: this seat's Muse session has expired

Five account-backed commands answered with the app's own sentence, not with data:

```
history.snapshot        ok=false  The saved link's connect failed, so History was not read:
                                   Muse authentication is missing or expired; sign in again.
connectors.snapshot     ok=false  Muse authentication is missing or expired; sign in again.
connections.refresh     ok=false  same
shared_agents.refresh   ok=false  same
activity.snapshot       ok=false  same
games.host_status       ok=false  same
```

The pages that cache rather than error report `loaded: false` with empty rows (threads,
tasks, library, feed, ideas, goals, memory, contacts, notes, calendar, mail) — consistent
with a bridge that could not authenticate, not with empty accounts.

**Consequence:** no live claim about *content* can be made from this seat right now. Sign-in
is an owner action (isolated browser sign-in through the app's own helper); it was not
attempted here. Everything below is wiring/shape evidence, and is labelled as such.

## 4. Parity against the 16.0 inventory

| 16.0 surface | Our client | Evidence now |
|---|---|---|
| Shared Agents catalog | page + `shared_agents.refresh` wired; read-only | command answers (auth-gated); page in rail |
| Shared agent definition / shares | read-only pane, shipped Dec 11 | DOM tests; command not exercised live |
| Meeting transcript | `chat.transcript` command exists, Chat panel | not exercised (needs a conversation with a meeting) |
| Games host status | `games.host_status` command exists, Settings pane | answers auth error, i.e. wired |
| Billing / wallet metadata | `billing` read exists | not exercised live |
| Connections (`peers.*`) | page + `connections.refresh` | auth-gated |
| Chat/Threads/Tasks/Feed/Library/Search/Memory/Ideas/Goals | shipped pages | wiring verified; live data blocked |
| Calendar/Mail/Contacts/Notes | local books + service reads | wiring verified; live data blocked |
| Local host / browser / computer | shipped locally | wiring verified |
| Usage purchase, Locked Use/CVM PIN, Photos, Apple Events, ScreenCaptureKit | not built | boundaries recorded in the 16.0 recon |

## 4a. Signed-in run (later the same day)

After the owner signed in, the same probe was walked again. The session answers, and the
pages that read on demand were asked for their reads (`*.refresh`) and then for their
snapshots again:

| Command | Live answer |
|---|---|
| `shell.snapshot` | account **Lotus** |
| `chat.snapshot` | `loaded: true`, 32 rows |
| `history.snapshot` | 14 rows |
| `threads.refresh` / `threads.snapshot` | `loaded: true`, 14 threads |
| `tasks.refresh` / `tasks.snapshot` | 34 schedules, 25 runs |
| `library.refresh` / `library.snapshot` | `total: 250`, 50 painted |
| `feed.refresh` / `feed.snapshot` | 27 cards |
| `ideas.refresh` / `ideas.snapshot` | 60 ideas |
| `goals.refresh` / `goals.snapshot` | 54 goals |
| `connectors.snapshot` | `loaded: true` |
| `connections.refresh` | `supported: true` |
| `activity.snapshot` | `loaded: true` |
| `shared_agents.refresh` | `supported: false` — this account does not offer Shared Agents |
| `upcoming.snapshot`, `settings.snapshot`, `desktop.snapshot`, `providers.snapshot`, `localhost.snapshot` | answer with held state |

Two reads answered a gateway failure rather than data, and both are service answers this
seat cannot turn into a pass:

- `chat.transcript` for a listed conversation that is not a meeting: the bridge maps a 404 to
  "no transcript", so a generic gateway failure means the route answered something else for
  this chat. It cannot be certified until a real meeting conversation exists.
- `games.host_status`: same shape — 404 would read "unavailable"; this account's route
  answered a failure instead.

`mail.refresh` answered its own sentence, "link a mailbox first" — correct state, not a defect.
`search`, `memory`, `contacts`, `notes` and `calendar` read on a query or an open, so their
snapshots stay empty until a press; their command wiring is what this walk proves.

## 5. What still is not proven

`chat.send` and a streamed reply; cancel; dictation; approval reads and any decision press;
the transcript of a real meeting; Shared Agents content (this account reports `supported:
false`); the games host state (service answered a failure); folder grants and local-host
dispatch on this seat (no grants are held). These need a press or a service that answers, not
more wiring.

## 6. Recommendation

1. Sign in on this seat (owner action), then re-run
   `MUSE_WINDOW_BIN=scripts/shell-probe.py ./target/debug/muse` — it now prints each page's
   real payload and is the cheapest way to re-certify every surface after any change.
2. Re-certify the eight "shipped" pages against 16.0 once signed in; the recon's table says
   they were not re-certified for 16.0.
3. Keep Meetings' ask/wrap-up/leave and the games surface as gaps; both need routes this
   client does not call yet.
