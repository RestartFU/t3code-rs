#!/usr/bin/env bash
set -euo pipefail

usage="usage: tests/install/run.sh <release-dir> <version>"
release_dir="$(cd "${1:?$usage}" && pwd)"
version="${2:?$usage}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
upstream_version="$(tr -d '[:space:]' < "$repo_root/UPSTREAM_VERSION")"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) key=linux-x64 ;;
  Linux-aarch64) key=linux-arm64 ;;
  Darwin-arm64) key=darwin-arm64 ;;
  *) echo "no installer test for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac

work="$(mktemp -d)"
server_pid=
cleanup() {
  [[ -z "$server_pid" ]] || kill "$server_pid" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

mkdir -p "$work/www/rs/v$version" "$work/www/upstream/v$upstream_version"
cp "$release_dir/t3code-rs-$version-$key.tar.gz" "$work/www/rs/v$version/"
(cd "$work/www/rs/v$version" && sha256sum ./*.tar.gz | sed 's| \./| |' > SHA256SUMS)

stem="t3-$upstream_version-$key"
mkdir -p "$work/fake/$stem"
printf '#!/bin/sh\necho %s\n' "$upstream_version" > "$work/fake/$stem/t3"
chmod 755 "$work/fake/$stem/t3"
tar -czf "$work/www/upstream/v$upstream_version/$stem.tar.gz" -C "$work/fake" "$stem"
(cd "$work/www/upstream/v$upstream_version" && sha256sum ./*.tar.gz | sed 's| \./| *|' > SHA256SUMS)

port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/www" >/dev/null 2>&1 &
server_pid=$!
for _ in $(seq 50); do
  curl -fs "http://127.0.0.1:$port/" >/dev/null && break
  sleep 0.1
done

run_install() {
  env -i PATH="/usr/bin:/bin" HOME="$work/home" SHELL=/bin/bash \
    T3CODE_RS_VERSION="$version" \
    T3CODE_RS_RELEASE_BASE_URL="http://127.0.0.1:$port/rs" \
    T3CODE_RELEASE_BASE_URL="http://127.0.0.1:$port/upstream" \
    sh "$repo_root/scripts/install.sh" "$@"
}

mkdir -p "$work/home"
run_install 2> "$work/first.log"
launcher="$work/home/.local/bin/t3code-rs"
target="$work/home/.t3code-rs/runtime/versions/$version"
fail() { echo "FAIL: $*" >&2; cat "$work/first.log" >&2; exit 1; }

[[ -x "$launcher" ]] || fail "no launcher at $launcher"
[[ "$("$launcher" --version)" == "$version" ]] || fail "launcher does not run $version"
[[ "$(cat "$target/.install-complete")" == "$version" ]] || fail "missing t3code-rs install marker"
[[ "$(cat "$target/upstream-version")" == "$upstream_version" ]] || fail "archive does not name the server version"
server_dir="$work/home/.t3/runtime/versions/$upstream_version"
[[ "$(cat "$server_dir/.install-complete")" == "$upstream_version" ]] || fail "missing server install marker"
[[ "$("$server_dir/t3")" == "$upstream_version" ]] || fail "server executable missing"
grep -qxF "$launcher" "$work/home/.t3code-rs/runtime/launchers" || fail "launcher not recorded"
grep -q "Installed t3code-rs $version" "$work/first.log" || fail "no success message"

run_install 2> "$work/second.log"
grep -q "t3code-rs $version is already downloaded" "$work/second.log" || fail "reinstall downloaded again"
grep -q "the T3 Code server $upstream_version is already downloaded" "$work/second.log" || fail "reinstall downloaded the server again"

printf '#!/bin/sh\necho mine\n' > "$launcher"
if run_install 2> "$work/third.log"; then
  fail "replaced a launcher it does not own"
fi
grep -q "another t3code-rs is already at" "$work/third.log" || fail "no ownership error"
[[ "$("$launcher")" == mine ]] || fail "user launcher was changed"

echo "install.sh: ok ($version, server $upstream_version, $key)"
