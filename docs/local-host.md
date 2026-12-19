# Account-linked Linux local host

This is a capability slice toward Muse-for-Mac parity, not a claim of full parity. The personal-account adapter and the Linux tool host are separate layers. No developer API key or Mac relay is used.

## Implemented backend boundary

- A persistent, explicitly started account-gateway control connection opens `POST /link-control`, advertises a narrow command manifest and accepts typed invocations. Registration requires an HTTP success **and** the matching positive registration acknowledgement. Socket creation is not registration.
- The transport executes no local commands. A separate Rust permission broker implements `files.search`, `files.read_text`, `files.create_text`, `files.edit`, `files.rename` and `files.delete` (to the desktop Trash).
- A local folder grant explicitly authorizes disclosure of its relative filenames and bounded UTF-8 contents to Muse. Account sign-in and the app's separate local file-browser grants do not implicitly grant the remote agent access.
- The first setup asks the person to choose folders and start the host. Chosen roots and read/write modes are saved owner-only, then restored automatically after the account reconnects on later app launches. Restores verify the directory's device and inode before granting it. Stop & revoke all clears remembered folders and turns off automatic startup.
- Every write requires a new, detail-specific approval: creation of a **new** file with its complete contents; an edit that replaces exactly one occurrence and is approved as the complete resulting text; a rename approved as source and destination; and a delete approved as a move to the Trash. There is no overwrite, no parent-directory creation, no permanent unlink and no shell. An edit whose file changed after the request is refused rather than applied.
- There is no shell, arbitrary executable, browser automation, screen capture, input injection, app control, provider connector or Linux background-task runner in this slice.

## Privacy and filesystem authority

A grant is read-write or read-only, chosen when the folder is granted. Under a read-only grant the broker refuses every mutation (`read_only`) before a proposal exists, while reads and search run as usual; the registered manifest marks each grant's mode so the agent knows the boundary before invoking. The mode is fixed for the grant's lifetime — changing it means revoking and re-granting.

Roots are pinned directory descriptors, not paths checked once and reopened later. Linux `openat2` beneath/no-symlink resolution confines remote paths. Replacing a granted pathname cannot redirect the capability to a different root. The grant follows the original directory inode after a rename; this is an inode-capability boundary, not a same-UID process sandbox.

The service sees opaque grant IDs and generic folder labels in the registered command definitions, never the absolute local root. Search results and read contents deliberately leave the device only under the explicit remote folder grant. Private absolute paths may be displayed in local settings; do not log proposals or tool results.

Reads reject special files, invalid UTF-8 and files above 64 KiB. Search returns regular-file basename substring matches, with at most 100 results, 10,000 scanned entries and 64 levels. Search is currently case-sensitive; symlink/special-file/error encounters fail closed rather than returning a misleading partial result. Empty queries match all regular filenames within the same bounds.

Approved creation stages an owner-only anonymous `O_TMPFILE`, verifies the complete bytes and publishes with a no-replace link. Unsupported kernel/filesystem operations fail closed; there is no less-safe fallback. Existing files and symlinks are never replaced. Failed/denied/expired/revoked proposals do not publish a new file.

An approved edit stages the resulting text the same way, preserves the original permission bits, re-checks that the name still resolves to the reviewed inode, renames atomically over it and reads the result back. An approved rename uses `renameat2(RENAME_NOREPLACE)` and verifies the moved inode. An approved delete moves the file into `$XDG_DATA_HOME/Trash` with a `[Trash Info]` record, never unlinks it, and fails `trash_failed` rather than falling back to destruction.

Invocation IDs cannot be replayed; immutable pending approvals expire against a monotonic deadline, capped at 120 seconds and bounded by the remote request's remaining budget. Revocation invalidates pending work and suppresses in-flight results. The UI/transport must stop result delivery before revoking grants, since an already returned result cannot be recalled. Disconnect and window close must stop the host, not merely hide its UI state.

## Account transport and compatibility

The host reuses the explicitly selected external community runtime and private account session through the existing credential-safe helper. That dependency remains installed outside the AppImage. The new sidecar is bundled beside `muse_account_bridge.py`; it imports that exact sibling path and does not duplicate authentication or scrape normal browser profiles.

Protocol source was inspected at first-party gadget SDK revision `f60347aeb851a1fe9438cfc388721776aa24f275`. The source-derived control stream is headerless `POST /link-control`, daemon service 0, with little-endian u32-prefixed JSON. Successful results use wire `payload`, not the local API's `output`. Encoded control messages are capped at 256 KiB, including JSON escape expansion. These facts and fake-protobuf tests do **not** prove that a personal-account session has the required service entitlement.

There is no automatic reconnect or result replay. Authentication failure, forbidden registration, protocol errors, unpair events, reset and EOF are explicit terminal states. The helper environment excludes provider secrets and Python/loader overrides. Stop is nonblocking to the GLib main loop; worker-owned process cleanup includes Linux parent-death protection.

Chat/device attribution must use the actual registered Linux node ID as `device_id` while that host is registered. The existing account's saved CLI/Mac node identity must not be overwritten.

The Linux node ID is **one persisted identity per installation**, not a per-start random value: it is read from `local-host-node-id` in the account config directory (owner-only, staged then renamed, corrupt values replaced), minted on first use and reused verbatim afterwards. A random id per start registers a new device every time, which makes attribution and pairing meaningless; the host fails closed rather than starting with an identity it could not save. Native integration and its lifecycle tests are a separate acceptance gate from the two backend crates.

## Evidence and outstanding gates

Backend source exists and has offline tests. The broker's independent review found a registration-boundary discovery bug; the registered command parameter descriptions/enums now include usable grant IDs, with a regression test that failed before the fix. Focused re-review passed. Transport review found a post-dequeue cancellation race; a new deterministic regression pauses outgoing request, registration and result frames, cancels, and checks none are subsequently sent. All three subcases failed before the guard and passed afterward; independent focused re-review passed. This does not promise atomic socket cancellation or recall of a send already entered. Native integration is tracked separately.

Native integration is implemented and offline-tested: a Local host rail page with explicit consent, folder grants via the owned chooser, immutable Allow-once/Deny approval cards with monotonic expiry, stop-before-revoke ordering on Stop/disconnect/error/window-close, and chat attribution to the installation's persisted Linux node ID only while registered. Device sends preserve the saved CLI node identity and default send path. Coverage: real-transport/fake-helper approval lifecycle tests, deny/expiry/revoke/stale-completion tests, device-dispatch/disconnect coupling tests and three separate-process display smokes; independent UI review passed with no findings.

No real account authentication, live host registration or actual cloud-agent invocation was performed by these backend tests. Fresh sign-in has since completed against the real service (read-only probe `connected=true threads=4 history_messages=20 schedules=32 runs=25`), and **live registration has been observed**: pressing Start in the packaged app produced a real acknowledgement (the page shows "Registered with Muse") for a granted scratch folder, using the installation's single persisted node id rather than a per-start device. An actual **agent invocation has since round-tripped**: `node.list` showed one Linux node with id `linux-f818441e5fe79c3fd56ad17a5d64a6ce` — the value persisted on disk, name `Linux`, platform `linux`, `device_family=homehub`, `online=True`, advertising `files.create_text`, `files.read_text` and `files.search` — and asking the agent to read `read-me.txt` in the granted folder returned its exact contents in the reply. Still unproven against the live service: an approval-gated create (exercised only by tests) and revocation during an in-flight invocation.

Required release checks:

1. The packaged shell window's Local host page obtains explicit host/folder consent and shows real connecting/registered/error states.
2. A controlled transport invokes real broker reads/searches on scratch files and delivers the real results.
3. An approval card in the shell window creates the exact new scratch file only after Allow once; Deny, expiry and revoke do not create it.
4. Account disconnect, scope changes, host stop and window close stop authority and drop stale results/cards.
5. Fresh account authentication and a real registration/read/create workflow are verified separately, or the precise blocking response is recorded without a success claim.
6. The final AppImage contains the verified sidecars, no saved credentials, and no bundled community/Meta protocol assets. Native Wayland and XWayland evidence remain distinct.

## Live gate runbook (owner's hand required)

Grants and approval presses are the owner's consent boundary, so this runs with them, not by them. Still unproven: an approval-gated create against the live service, and revocation during an in-flight invocation. Reads already round-tripped; expiry is covered by broker unit tests, not by this run.

Preconditions: the app is built with the Local host page; the account is linked (chat loads); no host session is running (page shows the disconnected notice).

Setup (their shell, exact commands):

```sh
mkdir -p ~/muse-gate
printf 'gate liveness\n' > ~/muse-gate/ping.txt
ls -la ~/muse-gate
```

Grant and start (their hand, Local host page):

1. Tick "I explicitly enable this local host…". Leave "Grant read-only" OFF (this gate exercises writes).
2. "Grant a folder to Muse…" → pick `~/muse-gate` only. Never home, Documents, or the repo.
3. "Start local host". Wait for the notice to read "This device keeps one identity across restarts…" — connecting is not registered. The device row names the registered node id; it must match `local-host-node-id` in the account config dir.

Step 0 — liveness (their chat with the agent): "Using my Linux host's granted folder, read `ping.txt` and quote it back." Expect the exact `gate liveness` line in the reply. If the agent cannot see the host tools, stop here and report that: registration did not advertise.

Step 1 — deny leaves nothing behind: "Using my Linux host's granted folder, create `refused.txt` containing exactly `should-not-exist`." When the card appears, check it names `files.create_text` and `refused.txt` and shows the content, then press **Deny**. Verify: `test ! -e ~/muse-gate/refused.txt && echo DENY-OK`. The activity log should show the approval requested and the denial.

Step 2 — allow creates the exact bytes: "Using my Linux host's granted folder, create `allowed.txt` containing exactly `gate-allowed-1`." Press **Allow once** within the countdown. Verify byte-exact:
```sh
printf 'gate-allowed-1' | cmp - ~/muse-gate/allowed.txt && echo ALLOW-OK
```
(note: no trailing newline both sides). The log should show auto-reply ok and the reply sent.

Step 3 — revocation mid-flight (deterministic, no racing): "Using my Linux host's granted folder, create `revoked.txt` containing exactly `should-not-exist`." When the card appears, do NOT press it — press **Stop & revoke all** instead. Verify: `test ! -e ~/muse-gate/revoked.txt && echo REVOKE-OK`, the cards list is empty, and the notice reads disconnected. The agent's request should fail, not hang silently — note whatever the agent reports.

Step 4 — extended (roadmap gate names edit and move; same card machinery): with the host re-granted and restarted, "replace the contents of `allowed.txt` with exactly `gate-allowed-2`" (Allow once; `cmp` again), then "rename `allowed.txt` to `moved.txt`" (Allow once; `ls`).

Cleanup: **Stop & revoke all**, then `rm -rf ~/muse-gate`. Confirm the notice reads "Disconnected. Grants revoked; new consent, folders and Start are required."

Report back per step: PASS/FAIL plus any deviation (card text, log lines, agent behavior). Do not edit this doc's evidence section until the run reports.

## Developer gates

The canonical `scripts/test-account.sh` now includes wire-contract tests using the selected external runtime's real protobuf classes with **fake network IO**. It rejects skipped tests. Install the pinned test runtime with `scripts/setup-account-bridge.sh`; the gate then finds that installation's interpreter by itself and fails with the command to run when it is missing, at another revision, or unusable from the current environment. `MUSE_ACCOUNT_TEST_PYTHON` selects a different interpreter, which CI and the AppImage container use for their own installs. This does not sign in or read credentials.

The AppImage builder installs the pinned runtime as a test-only dependency under `/opt/muse-test`; it is not copied into the distributable artifact. CI likewise installs a separate test runtime. Runtime-specific tests must not be silently skipped because an arbitrary system Python lacks those classes.

See [`muse-local-tools/API.md`](../crates/muse-local-tools/API.md) and [`muse-local-link/API.md`](../crates/muse-local-link/API.md) for exact types, resource bounds, error codes and source-versus-live verification limits.
