# Plan

## What makes reconnecting slow

Measured on a production install running upstream 0.1.13, from its own server traces and its
event-loop stall log:

1. **The server's event loop stalls.** The stall log has 46 entries of 2 to 15.4 s. During a stall
   Node cannot finish an HTTP request, a WebSocket upgrade or a pong. The largest traced costs at the
   time were GitHub reads (`pullRequests.detail`, 1,700 s cumulative across 331 calls, up to 11.5 s
   each), git status refreshes (`runGitCommand`, 1,945 calls) and JSON work on the same thread.
2. **The client turns a stall into a long wait.** `client-runtime`'s supervisor fails a connection
   that is not set up within 15 s. It then retries after `1 s × 2^(failures+1)`, with jitter, up to
   300 s (`packages/client-runtime/src/connection/supervisor.ts`). Two or three stalls in a row cost
   minutes.
3. **The data itself is fast.** When Node is not stalled, the snapshots a reconnect waits on are ready
   in 15 to 250 ms (`orchestration.subscribeShell`, `orchestration.subscribeThread`).

So the slow part is not the reads. It is the single JavaScript thread they share with everything else,
plus a client that treats a busy server as a dead one.

## Size of the job

| Upstream part | TypeScript lines, without tests |
| --- | ---: |
| `apps/server` | 415,700 |
| `packages/*` the server imports | about 300,000 |
| `apps/web` (the UI the desktop app shows) | 426,500 |
| `apps/desktop` (Electron shell) | 53,600 |
| `apps/mobile` | 195,800, plus 25,400 of Swift and Kotlin |
| `packages/client-runtime` (shared by web and mobile) | 98,900 |

That is about 1.5 million lines. The order below ships the reconnect fix first. Each step after it
removes a piece of Node or React Native, and the app stays usable at every step.

## Architecture

```
crates/
  t3-frame-parts    frame splitting and ack windows of /ws (rust-anything parity unit)
  t3-rpc            Effect RPC wire format
  t3-auth           session tokens, WebSocket tickets and DPoP proofs as the server checks them
  t3-daemon         the server front: owns the port and serves ported routes and methods
  t3-client-core    connection, auth, sync and state shared by the desktop and mobile apps
  t3-shell-model    the sidebar's thread list: grouping, status, shelves and sorting
  t3-thread-model   a thread's stream, history and timeline rows, and the commands it sends
  t3-provider-model provider status banners and the composer's model picker trigger
  t3-runtime        finds the pinned upstream server or installs it from upstream's release
  t3-cli            `t3code-client`, a command line client over t3-client-core
apps/
  desktop           GPUI app: sidebar, timeline, composer; starts its own daemon
  mobile            (planned) SwiftUI and Jetpack Compose over t3-client-core through UniFFI
parity/             one folder per ported unit: verbatim upstream source, rust-anything crate
tests/              preload, installer and end-to-end checks against the real upstream server
packaging/          npm launcher, AUR packages, icons, and desktop bundle metadata
scripts/            install.sh and install.ps1, and the release archive and bundle builders
```

Mobile follows Discord's Phoenix layout: native views on each platform, with all non-UI code in one
Rust core. The desktop app uses GPUI, which Phoenix uses for its desktop client.

## How equivalence is checked

- **Pure units** go through rust-anything: a verbatim copy of the upstream source at the pinned
  commit, `record`, `diff` and `gate`, with `check-verbatim.sh` catching upstream drift.
- **RPC methods and HTTP routes** need a differential harness. It runs upstream and the daemon side by
  side on copies of the same state, replays the same requests on both, and diffs the frames after
  removing trace ids and timestamps. `tests/e2e` is the first version of it.
- **UI** is checked with screenshots of the upstream web or mobile app and the Rust app on the same
  fixture state, per screen and per theme.

## Order of work

### Daemon

1. **Done: front and liveness.** The Rust front owns the port, keeps the client socket alive through
   Node stalls, and compresses outside Node.
2. **Done: reconnect handshake in Rust.** Tickets are verified and issued in Rust (payload signer,
   `auth_sessions`, DPoP proofs and replay markers), `/ws` is accepted before Node answers, and the
   environment descriptor falls back to Node's last answer. A reconnect's handshake no longer waits
   on Node.
3. **Reconnect reads.** Serve the first snapshot of `orchestration.subscribeShell` and
   `orchestration.subscribeThread` from the SQLite projections in Rust. Follow live changes from
   `orchestration_v2_events`. Reconnecting then costs a few milliseconds whatever Node is doing.
4. **Workspace I/O.** `projects.readFile`, `listEntries`, `searchEntries`, `searchContents`,
   `filesystem.*`, then `subscribeVcsStatus` and git status, the most frequent I/O in the traces.
5. **Source control.** Pull request and issue reads, the largest cumulative cost in the traces.
6. **Everything else**, in order of trace weight, ending with orchestration writes and the provider
   runtimes. When no request falls back to Node, the preload and Node go away.

### Client core, desktop and mobile

1. **Done: `t3-client-core`.** Port `client-runtime`'s connection, RPC session, auth and state.
   Reconnecting is the one deliberate change from upstream. A busy server that answers pings is not
   a failure, so nothing should back off for minutes. Pick a socket by racing the known routes. Show
   cached state while it connects.
2. **Desktop.** In progress. A GPUI app with upstream's layout and behavior, screen by screen: shell and sidebar,
   thread list, thread view and markdown, composer, terminal, diffs and review, pull requests and
   issues, settings. Screenshot parity runs against the web app.
3. **Mobile.** UniFFI bindings to `t3-client-core`, then SwiftUI and Compose screens that match
   `apps/mobile` one by one. The upstream native modules (terminal, diff, source text, voice,
   widgets) become Rust or platform code.

The layouts match upstream. The names, logos and icons do not, as upstream's
[trademark policy](https://github.com/pingdotgg/t3code/blob/main/TRADEMARK.md) requires.
