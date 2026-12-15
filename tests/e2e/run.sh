#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
version=${T3_VERSION:-0.1.16}
work=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT

cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p t3-daemon -p t3-cli
daemon="$root/target/release/t3code-daemon"

cd "$work"
npm init -y >/dev/null
npm install --silent "t3@$version" ws@8 >/dev/null
export T3CODE_HOME="$work/runtime-home"
./node_modules/.bin/t3 --version >/dev/null
upstream=$(ls -d "$T3CODE_HOME"/runtime/versions/"$version"/t3)

export T3CODE_MODE=web
export VITE_DEV_SERVER_URL=http://127.0.0.1:5999
export T3CODE_DEV_AUTH_TOKEN=e2e-dev-token-0123456789abcdef0123456789
export T3CODE_NO_BROWSER=1
export T3CODE_TEST_STALL_MS=${T3CODE_TEST_STALL_MS:-15000}
export NODE_OPTIONS="--require $root/tests/e2e/stall.cjs"

T3CODE_DAEMON_LOG=t3code_daemon=debug,warn "$daemon" --upstream "$upstream" serve --host 127.0.0.1 --port 3901 --base-dir "$work/daemon-home" >"$work/daemon.log" 2>&1 &
"$upstream" serve --host 127.0.0.1 --port 3902 --base-dir "$work/direct-home" >"$work/direct.log" 2>&1 &

wait_for() {
  for _ in $(seq 1 240); do
    curl -fs -o /dev/null "http://127.0.0.1:$1/" && return 0
    sleep 0.5
  done
  echo "port $1 never answered" >&2
  tail -50 "$work/daemon.log" "$work/direct.log" >&2
  return 1
}
wait_for 3901
wait_for 3902

server_pid() {
  pgrep -f -- "--port $1" | while read -r pid; do
    exe=$(readlink "/proc/$pid/exe" || true)
    [ "$exe" = "$(readlink -f "$upstream")" ] && echo "$pid"
  done | head -1
}

status=0
cp "$root/tests/e2e/client.mjs" "$root/tests/e2e/fastpath.mjs" "$work/"
node "$work/client.mjs" 3901 3902 "$(server_pid 3901)" "$(server_pid 3902)" || status=$?
node "$work/fastpath.mjs" 3901 3902 "$(server_pid 3901)" "$(server_pid 3902)" "$work/daemon.log" || status=$?
pairing_credential() {
  curl -fs -X POST -H "authorization: Bearer $T3CODE_DEV_AUTH_TOKEN" -H 'content-type: application/json' -d '{}' \
    "http://127.0.0.1:$1/api/auth/pairing-token" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).credential))'
}
client="$root/target/release/t3code-client"
for kind in bearer dpop; do
  echo "client core, $kind, through the daemon:"
  "$client" reconnect http://127.0.0.1:3901 "$(pairing_credential 3901)" "$kind" 3 || status=$?
done
echo "client core, direct:"
"$client" reconnect http://127.0.0.1:3902 "$(pairing_credential 3902)" dpop 2 || status=$?
echo "client core reconnecting while the server is stalled (round 1), through the daemon:"
"$client" reconnect http://127.0.0.1:3901 "$(pairing_credential 3901)" dpop 3 "$(server_pid 3901)" || status=$?
echo "client core reconnecting while the server is stalled (round 1), direct:"
"$client" reconnect http://127.0.0.1:3902 "$(pairing_credential 3902)" dpop 3 "$(server_pid 3902)" || status=$?
echo "attach to a running upstream server that owns its home, the way upstream's CLI signs in:"
"$client" attach "$work/direct-home" || status=$?
echo "attach to a server behind the daemon that owns its home:"
"$client" attach "$work/daemon-home" || status=$?
echo "launch a new thread with its first message, as the desktop's new-thread composer does:"
"$client" launch "$work/direct-home" "$work/launch-workspace" || status=$?
echo "desktop launch: spawn the daemon with a desktop bootstrap, pair, synchronize the shell:"
env -u T3CODE_MODE -u VITE_DEV_SERVER_URL -u T3CODE_DEV_AUTH_TOKEN -u NODE_OPTIONS -u T3CODE_HOME \
  PATH="$(dirname "$upstream"):$PATH" \
  "$client" local "$work/local-home" "$daemon" || status=$?
if [ "$status" -ne 0 ]; then tail -40 "$work/daemon.log"; fi
exit "$status"
