# Architecture

## Separation of concerns

- `muse-linux-core`: permission-scoped, read-only filesystem operations and policy tests; independent of GUI and network access.
- `muse-account`: typed account/history/tasks/send operations with a bounded Python subprocess. Account construction alone does not access credentials or the network; operations are explicit.
- `scripts/muse_account_bridge.py`: our allowlisted JSON sidecar over an explicitly selected external community Python environment. It imports the source checkout; no MCP server or raw API is exposed to the UI.
- `scripts/muse_account_login.py`: explicit user-controlled official Muse browser sign-in using an isolated Chromium-compatible profile and a narrowly scoped app-owned session jar. A compatible browser is an external prerequisite; fresh live sign-in has since been exercised against the real service (see the [roadmap](mac-parity-roadmap.md) P0 gate), while expiry/revocation are surfaced as explicit states.
- `apps/muse`: headless Rust state and command layer over GLib/GIO and OpenSSL (it links no GTK or WebKit) for the shell window — pages (chat, threads, tasks, upcoming, library, feed, memory, search, ideas, goals, connections, shared agents, calendar, mail, contacts, notes, activity, connectors, local host, browser, computer, settings) plus isolated browser sign-in. `apps/muse-window` is a separate Tauri 2 project (GTK 3 + WebKitGTK 4.1) that serves the React page (`apps/muse/ui/built/app.html`) and owns no state; the app spawns it as a child process, owns state, tickets and dispatch, and serves one-JSON-line commands (`*.snapshot`, `*.refresh`, presses) and control lines over the child's stdin/stdout pipe. Service reads run on worker threads; the GLib main loop never blocks. The GTK 4 renderer is retired — see [GTK retirement](gtk-retirement.md).
- `muse-local-link` + `muse-local-tools`: the account-linked local host — a persistent control connection that registers a narrow command manifest, and the descriptor-pinned `openat2` permission broker that executes approved invocations inside granted roots only. See [local host](local-host.md).
- `muse-meta-api` and `muse-agent-runtime`: one config-driven Model API adapter (official Meta endpoint, local loopback servers and keyed free tiers) plus the bounded read-only tool loop. These are not consumer Muse login or a local-host bridge for the account adapter.
- Future local connectors: narrow typed capabilities with grants and auditable results, never an unrestricted shell or whole-home-directory API.

## Model providers

`muse-meta-api` holds one `ProviderConfig` (display name, endpoint, model, dialect and an optional key) and one `ModelClient`, so every provider runs through the same runtime tool loop. The endpoint policy is checked once, at construction: `https` anywhere, plain `http` only to loopback, so a keyed provider can never be configured to send its key in the clear to another machine. A key stays in process only -- never a config file, the keyring, an environment variable or a log -- and the config's `Debug` prints it as `[redacted]`.

A `Responses` provider (Meta, LM Studio) gets flat tool schemas, `store: false` and encrypted reasoning replay. A `Chat` provider (Ollama, llama.cpp, Groq, OpenRouter, Cloudflare Workers AI, Gemini, optional Cohere) is translated in `chat`: the runtime's Responses-shaped history becomes role messages (the instructions as one `system` message, a `function_call` folded into the assistant turn as `tool_calls`, a `function_call_output` as a `tool` message, encrypted reasoning dropped, consecutive assistant turns merged for strict providers), and the reply is reshaped back into the output items the runtime appends.

The harness owns the providers, so it owns their probe: `crates/muse-agent-runtime/src/local_providers.rs` probes `127.0.0.1` for the three local servers, with no HTTP request, key or model id of its own (its ports are the same `muse-meta-api` constants the local provider constructors build their endpoints from, so a port change happens in that one place). `apps/muse` depends on the runtime for that one call, runs it on a worker thread, and answers `settings.local_servers` with the line as an additive second source in the shell's Models pane, so a slow port never holds a paint. The account's own `auto/auto` picker is untouched, and a probe proves a listening port, not a loaded model.

`apps/muse` also makes those providers usable, as a third model source beside the account's picker rather than a replacement for it. The Models pane's sheet in the shell window (`apps/muse/src/providers.rs`) types a free tier's key, holds it in process memory only -- never a config file, the keyring, an environment variable, a log or an error -- lists which tiers hold one without printing it, and clears one on a press; no command reply carries the key back to the page. A choice there names the provider a turn uses (`none` returns to the account's model), and the composer's own `auto/auto` picker and its `model.set` path are never written by any of it. With a provider chosen, a send runs `muse-agent-runtime`'s `AgentSession` on a worker thread and appends the answer to the history the shell window renders; the conversation's own session travels to the worker and back, so a follow-up remembers the turns before it and leaving the thread resets it (an answer that lands after a switch is dropped, never painted into the chat shown then), and there is no streaming; a provider turn holds the same send slot as the account's, so a press while one is in flight waits in the composer's line instead of dispatching a second worker. Local servers go keyless over loopback-only plain HTTP, a keyed tier uses the key the sheet holds, and a provider with no key is reported as unconfigured instead of being attempted.

**Honest edges: no live endpoint has been called.** Not one provider in this tree has answered a real request. No Ollama, llama.cpp or LM Studio server took a turn, and no free-tier endpoint -- Groq, OpenRouter, Cloudflare Workers AI, Gemini, Cohere -- was called with a real key. The only wire proof is a loopback `TcpListener` mock in the tests (`crates/muse-meta-api/src/chat.rs`, `apps/muse/src/providers.rs`), so each provider's live wire shape and every real key remain unverified; the first real call is where a drift in either will show.

**Honest edges: free tiers churn, so nothing is load-bearing on them.** GitHub Models retired on 30 July 2026 and Mistral dropped API access from its free mode, so a listed free tier can stop answering without a code change here; Cerebras offers a $5 30-day trial and SambaNova about 20 requests a day rather than a standing free tier. The account's own model picker and the three local servers are unaffected when a free tier disappears, so nothing here depends on one still being there.

## Muse.ai account link and local-host bridge are core requirements

The goal is the user's existing Muse personal agent plus permissioned Linux capabilities—not a website wrapper, a separate model client, or a Mac relay. Account continuity and local-host integration are separate requirements. Account continuity runs through an **unsupported authenticated community adapter**. Local-host integration is a separate layer on top of it: the explicitly started local host registers this machine under one persisted node identity and dispatches a narrow file manifest through the Rust permission broker — live registration and an agent-to-Linux read have been exercised against the real service (see [local host](local-host.md) and the [roadmap](mac-parity-roadmap.md)). Neither layer is full Mac parity.

```text
Shell window (React page) -> state layer (apps/muse) -> muse-account
  -> our JSON sidecar -> selected Python environment
                        -> external pinned muse-mcp source
                        -> Muse account/personal-agent gateway

Files view -> muse-linux-core -> selected read-only folder
Local host -> muse-local-link -> muse-local-tools broker -> granted folders only
```

The account interface is an allowlist, not a general route method: `connect`, `identity`, `history`, `watch`, `activity`, `cancel`, `approvals`, `decide`, `permissions`, `revoke`, `tasks`, `delete_task`, `artifacts`, and `send`. Internally, task routes are restricted to `tasks.list` (schedules) and `tasks.runs` (executions), and approval reads/decisions plus the grants listing and revocation go through the sentinel service on their own connection. Do not expose a general route method, account-backed remote filesystem, or local command execution. Selected local files are not automatically shared with the account-linked agent — only an explicit local-host folder grant does that, and only inside the granted root.

Prompt dispatch may trigger the personal agent's existing remote capabilities. It is an explicit external action. Send once, then verify through scoped history: prompt persistence is not assistant completion. Uncertain outcomes must not cause automatic retry. Read operations, history scope, identity, and task shapes need real-account checks separate from offline tests.

## Authentication and trust boundaries

App credentials default to `${XDG_CONFIG_HOME:-$HOME/.config}/unofficial-muse-for-linux/account`. Existing `${XDG_CONFIG_HOME:-$HOME/.config}/muse-cli` credentials are used only after an explicit user choice. Account directories must be user-owned/private and jars regular private files; reject symlinks and insecure permissions rather than changing arbitrary paths. The browser helper captures only Muse `hatch_sess` into a mode-0600 jar; passwords and API keys never pass through app forms. This is permission-protected plaintext storage, not a keyring. Disconnect/local deletion is not proof of server-side revocation.

Treat the selected interpreter, source checkout, dependencies, and browser as trusted local code running with the user's privileges; the subprocess is **not a sandbox**. Keep credentials out of argv, logs, crash reports, Rust values, and JSON results. Project typed response projection and fixed errors do not make arbitrary upstream payloads safe to log.

The community gateway protocol is internal/unversioned and may change or stop working. Unsupported status is an explicit compatibility/security disclosure, not a reason to substitute the developer API and claim continuity. The first-party phone/BLE Linux gadget path is a different device-token protocol and is not integrated here. See [account integration](account-integration.md) for source/license provenance, setup, data flow, and limits.

## Linux desktop boundary

Use XDG desktop portals for file selection, screen capture, and remote desktop/input where supported; use accessibility and provider-specific APIs for semantic context. Muse sign-in authorizes account access, not access to the Linux machine. Each future local action needs its own Linux permission, action-specific approval when sensitive, denial behavior, and verified side effects. Missing portals/providers must appear unavailable, not simulated.

AppImage packages the program, not host desktop-session services or a Python/browser runtime. Launch evidence includes native Wayland (Dec 6, 2026) and XWayland on KDE Wayland.

## Dependency and asset policy

The AppImage contains the Rust state layer and shell-window binaries, plus our four Python sidecars (`muse_account_bridge.py`, `muse_account_login.py`, `muse_account_host.py`, `muse_local_host.py`) under `usr/share/unofficial-muse-for-linux/account/`. The community source, `routes.json`, `desc*.bin`, Meta-extracted code/assets, Python venv, and all account state stay external. The installer fetches the reviewed community commit into a new per-user directory, never overwrites an existing tree, never runs as root, and performs no authentication.

Keep this project's GPL-3.0-only license and non-affiliation notice. The external community repository declares MIT licensing and protocol material derived from the web client; preserve its provenance rather than relabeling it as ours. No proprietary app binaries/assets, shared hidden credentials, or credential-bearing distribution are included.
