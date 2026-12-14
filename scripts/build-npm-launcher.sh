#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: build-npm-launcher.sh <version> [output-dir]}"
output_dir="${2:-npm-packages}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

mkdir -p "$output_dir"
output_dir="$(cd "$output_dir" && pwd)"
scratch="$(mktemp -d "$output_dir/.launcher-XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
stage="$scratch/package"
mkdir -p "$stage/bin"
install -m 755 "$repo_root/packaging/npm/t3code-rs.mjs" "$stage/bin/t3code-rs.mjs"
cp "$repo_root/LICENSE" "$stage/LICENSE"
cp "$repo_root/packaging/npm/README.md" "$stage/README.md"
cat > "$stage/package.json" <<JSON
{
  "name": "t3code-rs",
  "version": "$version",
  "description": "Unofficial Rust front for the T3 Code server. Downloads the executable for this platform from the GitHub Release.",
  "license": "MIT",
  "repository": {
    "type": "git",
    "url": "git+https://github.com/RestartFU/t3code-rs.git"
  },
  "bin": {
    "t3code-rs": "./bin/t3code-rs.mjs"
  },
  "files": [
    "bin"
  ],
  "engines": {
    "node": ">=20.11"
  }
}
JSON
tar -czf "$output_dir/t3code-rs.tgz" -C "$scratch" package
rm -rf "$output_dir/t3code-rs"
mv "$stage" "$output_dir/t3code-rs"
echo "[npm-launcher] Wrote $output_dir/t3code-rs and $output_dir/t3code-rs.tgz"
