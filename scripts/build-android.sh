#!/usr/bin/env bash
set -euo pipefail

version="$1"
shift
tasks=("$@")
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cache="${XDG_CACHE_HOME:-$HOME/.cache}"
export ANDROID_HOME="${ANDROID_HOME:-$cache/android-sdk}"
ndk="$ANDROID_HOME/ndk/28.2.13676358"
host="$(uname -s | tr '[:upper:]' '[:lower:]')-x86_64"
bin="$ndk/toolchains/llvm/prebuilt/$host/bin"
api=26

build_core() {
  local target="$1" abi="$2"
  local env_target="${target//-/_}"
  local upper
  upper="$(tr '[:lower:]' '[:upper:]' <<<"$env_target")"
  rustup target add "$target" >/dev/null 2>&1
  env \
    "CC_$env_target=$bin/$target$api-clang" \
    "CXX_$env_target=$bin/$target$api-clang++" \
    "AR_$env_target=$bin/llvm-ar" \
    "CARGO_TARGET_${upper}_LINKER=$bin/$target$api-clang" \
    cargo build --release --target "$target" -p t3-mobile --lib
  install -Dm644 "target/$target/release/libt3_mobile.so" \
    "apps/android/app/src/main/jniLibs/$abi/libt3_mobile.so"
}

cargo build -p t3-mobile
rm -rf target/bindings
cargo run -q -p t3-mobile --features bindgen --bin uniffi-bindgen -- generate \
  --library target/debug/libt3_mobile.so --language kotlin --no-format --out-dir target/bindings

build_core aarch64-linux-android arm64-v8a
build_core x86_64-linux-android x86_64

cd apps/android
./gradlew --console=plain --no-daemon "-PappVersion=$version" "${tasks[@]}"
