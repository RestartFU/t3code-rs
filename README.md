# t3code-rs

> **Unofficial.** This project is not affiliated with, endorsed by, or maintained by T3 Tools, Inc.
> It is derived from the MIT-licensed [T3 Code source](https://github.com/pingdotgg/t3code) and uses
> none of its logos, wordmarks or icons.

A Rust rewrite of T3 Code: the daemon, a GPUI desktop app and native mobile apps over one shared Rust
core. The behavior must match upstream exactly. Every piece that moves to Rust is checked against the
upstream code it replaces before it ships.

The first goal is reconnecting without the wait. See [docs/PLAN.md](docs/PLAN.md) for the measurements
behind that, the architecture and the order of work.

## Status

| Part | State |
| --- | --- |
| `t3code-daemon` | Runs the upstream server behind a Rust front; serves the whole reconnect handshake in Rust |
| Shared client core (`t3-client-core`) | Pairs (bearer, DPoP, desktop bootstrap), connects, follows the server config and shell, and resumes streams from their last sequence; reconnects in 15–40 ms. `t3code-client` drives it |
| Shell and thread models (`t3-shell-model`, `t3-thread-model`) | Upstream's sidebar grouping, status pills and shelves, and its thread stream, history merge and timeline rows, ported with their tests |
| Server runtime (`t3-runtime`) | Finds the pinned upstream server, or installs it from upstream's release exactly as upstream's installer does |
| Provider model (`t3-provider-model`) | Upstream's provider status banner and composer model picker trigger, checked against a captured 0.1.16 server config |
| Desktop (GPUI) | Launches the daemon itself, shows the sidebar and the thread timeline, and sends messages. Settings, terminal, diffs and the right panel are next |
| Android (Compose over `t3-mobile`, the shared Rust core) | Pairs by QR code or address, lists threads across environments, shows the timeline, answers approvals and questions, sends messages and starts threads. Model picker, attachments, terminal, diffs and notifications are next |
| iOS (SwiftUI over the same core) | Planned |

## Install

Releases follow upstream's installation setup on every platform, under the `t3code-rs` name.

macOS (Apple silicon) and Linux:

```sh
curl -fsSL https://github.com/RestartFU/t3code-rs/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/RestartFU/t3code-rs/releases/latest/download/install.ps1 | iex
```

npm: `npm install -g t3code-rs`. Arch Linux: `t3code-rs-bin` or `t3code-rs-nightly-bin` from the AUR.
The desktop app ships as `.dmg` and `.zip` for macOS (arm64 and x64), `.AppImage` and `.deb` for
Linux (x64 and arm64), and an `.exe` installer for Windows (x64 and arm64), on the
[releases page](https://github.com/RestartFU/t3code-rs/releases).

The Android app (8.0 or newer) is the `.apk` on the same page. It pairs with any T3 Code server or
t3code-rs daemon your phone can reach, on your network or tailnet.

The installers take the same settings as upstream's, with a `T3CODE_RS_` prefix: `T3CODE_RS_CHANNEL`
(`stable`, `nightly` or `preview`), `T3CODE_RS_VERSION`, `T3CODE_RS_HOME` (default `~/.t3code-rs`),
`T3CODE_RS_INSTALL_BIN_DIR` (default `~/.local/bin`) and `T3CODE_RS_RELEASE_BASE_URL`. The archive
is checked against the release's `SHA256SUMS` and unpacked into
`$T3CODE_RS_HOME/runtime/versions/<version>`, and a `t3code-rs` launcher goes into the bin folder.

t3code-rs does not redistribute upstream's server. The installer, the npm launcher and the daemon
itself install the T3 Code server version in [UPSTREAM_VERSION](UPSTREAM_VERSION) from
[upstream's own release](https://github.com/pingdotgg/t3code/releases), verified against its
`SHA256SUMS`, into `$T3CODE_HOME/runtime/versions/<version>` (default `~/.t3`). That is the folder
upstream's installer uses, so an existing upstream install of that version is reused.

## The daemon today

`t3code-daemon` takes the same arguments as the upstream `t3` server binary and runs it as a child
process. The Rust front owns the public port. A small preload, loaded with `--require`, moves the
server's listener onto a private unix socket and leaves everything else unchanged:

- Node still believes it listens on the configured host and port. Auth policy, advertised endpoints,
  pairing links and `server-runtime.json` are the same as upstream.
- Each connection starts with the client's real address, so Node's address checks (private network
  only, Tailscale peer, direct route) see the real client.
- A failed public bind reaches Node as the same `listen` error it would have raised itself.

On `/ws` the front reads the Effect RPC frames. Requests, acks and interrupts go to the server
byte for byte. The front answers RPC pings itself and sends the idle heartbeat itself. Neither is
ever inserted inside a split frame. When Node's event loop stalls, the client therefore sees a live
socket instead of timing out and backing off. The front compresses with permessage-deflate on
the client side. That work used to run on Node's event loop.

### Reconnecting without Node

A client reconnects in four steps: it checks `/.well-known/t3/environment` (2.5 s timeout), mints a
ticket at `POST /api/auth/websocket-ticket[/rpc|/media]`, opens `/ws`, and waits for its first
server config. Once the socket is open the client allows 75 s for that config, so a stall only hurts
while the first three steps wait on Node. The front now answers all three itself:

- **Tickets.** Bearer and DPoP sessions are verified like `SessionStore.verify`, against the same
  signing key (`secrets/server-signing-key.bin`) and `auth_sessions` rows. DPoP proofs are checked
  like `verifyDpopProof` and consumed through the same replay marker files, so a proof Rust accepts
  cannot be replayed against Node. The ticket is signed exactly as Node signs it.
- **Socket.** A `/ws` upgrade with a ticket that verifies is accepted at once. The upgrade is replayed
  to Node in the background and frames wait in the front until Node takes the socket.
- **Descriptor.** Served from Node's last answer if Node has not answered within 300 ms. Node itself
  falls back to its last values after 1 s.

The front answers only when it has proved that Node would give the same answer, with enough time
left that Node still agrees when it catches up. Every other case goes to Node unchanged, including
every error, cookie and dev-token request it cannot prove and the first request after a start.
Response headers are copied from Node's own last answer to the same kind of request. The preload
tells the front where Node keeps its state by reporting the directory of the `statev2.sqlite` it
opens.

Measured against the real upstream 0.1.16 server with a 15 s event-loop stall injected
(`tests/e2e`):

| | Through the daemon | Direct to Node |
| --- | --- | --- |
| RPC ping while Node is stalled | 1–6 ms | 18.6–20.8 s |
| Whole reconnect (descriptor, ticket, socket), bearer and DPoP | done 511 ms after the stall began | waits out the stall |
| Ticket while Node is stalled | 1.2 ms (bearer), 4.3 ms (DPoP) | waits out the stall |
| Ticket, upgrade and descriptor headers | same as Node | |
| Bad ticket, replayed DPoP proof, revoked session | same status and body | |
| `server.probe`, `server.getConfig` | same | same |

```sh
t3code-daemon --upstream ~/.t3/runtime/versions/0.1.16/t3 serve --host 0.0.0.0 --port 3773
```

`--upstream` points at the server executable itself, not the npm launcher. Without it, the daemon
runs the server version in [UPSTREAM_VERSION](UPSTREAM_VERSION) from `$T3CODE_HOME/runtime/versions`,
and installs it from upstream's release first when it is missing. On a platform upstream ships no
server build for, such as an Intel Mac, it looks for `t3` on `PATH` instead.

## Checks

```sh
cargo test                                      # Rust unit tests
node --test tests/preload/preload.test.mjs      # the listen redirect and peer header
tests/e2e/run.sh                                # daemon vs. upstream, real server from npm
tests/visual/run.sh                             # upstream web UI vs. GPUI desktop, same seeded state
tests/install/run.sh <archive-dir> <version>    # install.sh against a built CLI archive
scripts/build-android.sh 0.1.0 assembleDebug    # Android APK; scripts/android-deps.sh installs the SDK
tests/android/run.sh <apk> <out-dir>            # the APK in a running emulator against upstream's server
parity/run.sh                                   # rust-anything record, diff and gate per ported unit
```

`parity/` holds the ported units checked with [rust-anything](https://github.com/erkamyaman/rust-anything).
Each unit holds a verbatim copy of the upstream source at the commit in [UPSTREAM](UPSTREAM).
`parity/check-verbatim.sh` fails when upstream drifts from that copy. The frame-splitting unit passes its
gate with 436/436 recorded cases and about 150 fresh and perturbed inputs.

## License

MIT, like upstream. See [LICENSE](LICENSE).
