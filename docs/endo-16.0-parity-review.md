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

Two reads first answered a gateway failure rather than data, and the cause was this seat, not
the service: the installed adapter was still at the previous pin (`7419708`, 259 routes) while
the tree pins `7794a4e` (270 routes, the 16.0 meeting and games routes). Re-provisioning the
adapter from the tree's own installer fixed both, and they now certify:

- `games.host_status` -> `{"state": "unavailable", "line": "Games host: unavailable", "ok": true}`
- `chat.transcript` for a listed conversation that is not a meeting ->
  `{"status": "none", "lines": [], "ok": true}` (the 404 the Mac client calls "no transcript")

That re-provisioning also exposed a rough edge now fixed in `scripts/setup-account-bridge.sh`:
a seat installed under the older layout has a symlink at the prefix, and the installer answered
a bare `File exists: 'account-bridge'`. It now says what is there — a symlink or a directory —
and what to do (move it aside or pass `--prefix`).

`mail.refresh` answered its own sentence, "link a mailbox first" — correct state, not a defect.
`search`, `memory`, `contacts`, `notes` and `calendar` read on a query or an open, so their
snapshots stay empty until a press; their command wiring is what this walk proves.

## 4b. The window, pressed (AT-SPI)

With the session's accessibility bus reachable again, `scripts/gui-walk.py` pressed every rail
page in the running window over AT-SPI and read back what the page painted. All pages switched
(`pressed=True`), and the content pages carried live rows: Feed with the day's units
("Copilot Studio agent blocking ends December 23…", "GE-Proton 11-18 is out today…"), Ideas with
four cards, Goals with four goals, Settings with its panes (ACCOUNT, PLAN AND BILLING,
INVITES). Chat painted the open conversation's history side by side with its transcript.

That is the GUI-side counterpart to the command walk: the same dispatcher, reached by a press
instead of a ticket.

## 4c. One real turn (send, stream) — and the crash it found

`scripts/chat-probe.py` (a window stand-in like the shell probe, but interactive) opened a new
conversation, sent `"Hermes probe: reply with the single word PONG and nothing else."`, and
polled the snapshot while the answer streamed: the assistant row grew from empty to `PONG`
across the polls, and both `chat.send` answers came back `ok` (280 µs, 417 µs).

**The first run aborted the process.** `web_send` painted the composer through a `RefCell`
guard that lived to the end of its block, and `send_text_scoped` then re-borrowed the same
composer to mark the send — `RefCell already borrowed` at `app.rs:2187`, a non-unwinding panic.
Every page Send would have aborted the app. Fixed by scoping the guard, with a regression test
(`a_page_send_without_a_client_is_refused_instead_of_panicking`) that walks the same path.

**Cancel is not certified.** Two attempts sent the prompt `chat.stop` 0.5 s and 1.0 s after the
send; both times the service answered `cancelled: false` ("Nothing was running.") and the turn
left its user row with no assistant row. That is either a turn that finished faster than the
stop or one the stop emptied — this account cannot distinguish them, so the row stays open
rather than claimed.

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
