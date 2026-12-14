#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../../../.." && pwd)
version=${T3_VERSION:-0.1.16}
out=${1:-$root/target/provider-fixture}
work=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$out"
out=$(cd "$out" && pwd)

cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p t3-cli

cd "$work"
npm init -y >/dev/null
npm install --silent "t3@$version" >/dev/null
export T3CODE_HOME="$work/runtime-home"
./node_modules/.bin/t3 --version >/dev/null
upstream=$(ls -d "$T3CODE_HOME"/runtime/versions/"$version"/t3)

home="$work/server-home"
"$upstream" serve --host 127.0.0.1 --port 3904 --base-dir "$home" --no-browser >"$work/server.log" 2>&1 &
for _ in $(seq 1 240); do
  curl -fs -o /dev/null http://127.0.0.1:3904/.well-known/t3/environment && break
  sleep 0.5
done
credential=$("$upstream" auth pairing create --base-dir "$home" --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).credential))')

curl -fs http://127.0.0.1:3904/.well-known/t3/environment >"$out/environment.json"
"$root/target/release/t3code-client" config http://127.0.0.1:3904 "$credential" "$out/config.json"
node -e '
const fs = require("fs");
const [config, environment, version, target] = process.argv.slice(1);
const { providers, settings } = JSON.parse(fs.readFileSync(config, "utf8")).config;
const { label } = JSON.parse(fs.readFileSync(environment, "utf8"));
const fixture = { t3Version: version, environmentLabel: label, providers, settings };
fs.writeFileSync(target, JSON.stringify(fixture, null, 2) + "\n");
' "$out/config.json" "$out/environment.json" "$version" "$out/upstream-$version.json"
ls -l "$out"
