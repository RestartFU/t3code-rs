#!/usr/bin/env bash
set -euo pipefail

version=6.0.0
root=$(cd "$(dirname "$0")/.." && pwd)
if ! command -v rust-anything >/dev/null || [ "$(rust-anything --version)" != "rust-anything $version" ]; then
  dir=$(mktemp -d)
  curl -fsSL -o "$dir/ra.tgz" "https://github.com/erkamyaman/rust-anything/releases/download/v$version/rust-anything-v$version-x86_64-unknown-linux-gnu.tar.gz"
  tar xzf "$dir/ra.tgz" -C "$dir"
  export PATH="$dir/rust-anything-v$version-x86_64-unknown-linux-gnu:$PATH"
fi

"$root/parity/check-verbatim.sh"
for crate in "$root"/parity/*/rust/*-rs; do
  echo "== $crate"
  rust-anything record "$crate"
  rust-anything build "$crate"
  rust-anything diff "$crate"
  rust-anything gate "$crate"
done
