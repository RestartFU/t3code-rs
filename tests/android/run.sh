#!/usr/bin/env bash
set -euo pipefail

apk=$(realpath "$1")
out=$(mkdir -p "$2" && cd "$2" && pwd)
root=$(cd "$(dirname "$0")/../.." && pwd)
version=${T3_VERSION:-0.1.16}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp "$root/tests/android/drive.mjs" "$work/"
cd "$work"
npm init -y >/dev/null
npm install --silent "t3@$version" >/dev/null
export T3CODE_HOME="$work/runtime-home"
./node_modules/.bin/t3 --version >/dev/null
upstream=$(ls -d "$T3CODE_HOME"/runtime/versions/"$version"/t3)

node "$work/drive.mjs" "$upstream" "$root/target/release/t3code-client" "$apk" "$work" "$out"
