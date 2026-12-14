#!/usr/bin/env bash
set -euo pipefail

usage="usage: build-cli-archive.sh <version> <linux|darwin|win32> <x64|arm64> <binary-dir> [output-dir]"
version="${1:?$usage}"
platform="${2:?$usage}"
arch="${3:?$usage}"
binary_dir="${4:?$usage}"
output_dir="${5:-release}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

executable=t3code-daemon
[[ "$platform" == win32 ]] && executable=t3code-daemon.exe
stem="t3code-rs-${version}-${platform}-${arch}"
mkdir -p "$output_dir"
output_dir="$(cd "$output_dir" && pwd)"
stage_root="$(mktemp -d)"
trap 'rm -rf "$stage_root"' EXIT
content="$stage_root/$stem"
mkdir -p "$content"
cp "$binary_dir/$executable" "$content/$executable"
chmod 755 "$content/$executable"
tr -d '[:space:]' < "$repo_root/UPSTREAM_VERSION" > "$content/upstream-version"
printf '\n' >> "$content/upstream-version"
cp "$repo_root/LICENSE" "$content/LICENSE"

if [[ "$platform" == win32 ]]; then
  archive="$output_dir/$stem.zip"
  rm -f "$archive"
  # Windows' own bsdtar writes zip; the GNU tar of Git Bash cannot.
  "$(cygpath -u "${SYSTEMROOT:-C:\\Windows}")/System32/tar.exe" -a -c -f "$(cygpath -w "$archive")" -C "$(cygpath -w "$stage_root")" "$stem"
else
  archive="$output_dir/$stem.tar.gz"
  tar -czf "$archive" -C "$stage_root" "$stem"
fi
echo "[cli-archive] Wrote $archive"
