#!/bin/sh
set -e
export DEBIAN_FRONTEND=noninteractive
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}"
SDK="${ANDROID_HOME:-$CACHE/android-sdk}"
TOOLS_VERSION=13114758

if ! command -v java >/dev/null; then
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends openjdk-17-jdk-headless unzip curl >/dev/null
fi

SDKMANAGER="$SDK/cmdline-tools/latest/bin/sdkmanager"
if [ ! -x "$SDKMANAGER" ]; then
  mkdir -p "$SDK/cmdline-tools"
  archive="$(mktemp)"
  curl -fsSLo "$archive" "https://dl.google.com/android/repository/commandlinetools-linux-${TOOLS_VERSION}_latest.zip"
  unzip -q "$archive" -d "$SDK/cmdline-tools"
  mv "$SDK/cmdline-tools/cmdline-tools" "$SDK/cmdline-tools/latest"
  rm "$archive"
fi
yes | "$SDKMANAGER" --sdk_root="$SDK" --licenses >/dev/null 2>&1 || true
"$SDKMANAGER" --sdk_root="$SDK" "platforms;android-36" "build-tools;36.0.0" "platform-tools" "ndk;28.2.13676358" >/dev/null
