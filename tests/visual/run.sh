#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
version=${T3_VERSION:-0.1.16}
out=${1:-$root/target/visual}
title="Serve the reconnect handshake in Rust"
work=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$out"
out=$(cd "$out" && pwd)

"$root/scripts/desktop-deps.sh" >/dev/null
cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p t3-cli
cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p t3-desktop --example render

cd "$work"
npm init -y >/dev/null
npm install --silent "t3@$version" playwright@1.64.1 >/dev/null
npx --yes playwright install --with-deps chromium >/dev/null
export T3CODE_HOME="$work/runtime-home"
./node_modules/.bin/t3 --version >/dev/null
upstream=$(ls -d "$T3CODE_HOME"/runtime/versions/"$version"/t3)

home="$work/server-home"
"$upstream" serve --host 127.0.0.1 --port 3903 --base-dir "$home" --no-browser >"$work/server.log" 2>&1 &
for _ in $(seq 1 240); do
  curl -fs -o /dev/null http://127.0.0.1:3903/.well-known/t3/environment && break
  sleep 0.5
done

credential() {
  "$upstream" auth pairing create --base-dir "$home" --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).credential))'
}

curl -fs http://127.0.0.1:3903/.well-known/t3/environment >"$out/environment.json"
"$root/target/release/t3code-client" seed http://127.0.0.1:3903 "$(credential)" "$work/workspaces" "$out/shell.json"
"$root/target/release/t3code-client" config http://127.0.0.1:3903 "$(credential)" "$out/config.json"
cp "$root/tests/visual/shoot.mjs" "$work/"
node "$work/shoot.mjs" http://127.0.0.1:3903 "$(credential)" "$out/shell.json" "$out" "$title" || { tail -40 "$work/server.log"; exit 1; }
for scheme in dark light; do
  "$root/target/release/examples/render" "$out/shell.json" "$out/desktop-$scheme.png" "$scheme" "$out/environment.json" "$out/config.json" "$title"
done
ls -l "$out"
