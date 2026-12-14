#!/usr/bin/env bash
set -euo pipefail

usage="usage: build-desktop-artifact.sh <version> <linux|mac|win> <x64|arm64> <binary-dir> [output-dir]"
version="${1:?$usage}"
platform="${2:?$usage}"
arch="${3:?$usage}"
binary_dir="$(cd "${4:?$usage}" && pwd)"
output_dir="${5:-release}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
product=t3code-rs
mkdir -p "$output_dir"
output_dir="$(cd "$output_dir" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

linux() {
  local appimage_arch deb_arch
  case "$arch" in
    x64) appimage_arch=x86_64 deb_arch=amd64 ;;
    arm64) appimage_arch=aarch64 deb_arch=arm64 ;;
    *) echo "unsupported arch $arch" >&2; exit 1 ;;
  esac

  local appdir="$stage/$product.AppDir"
  install -Dm755 "$binary_dir/t3code-desktop" "$appdir/usr/bin/t3code-desktop"
  install -Dm755 "$binary_dir/t3code-daemon" "$appdir/usr/bin/t3code-daemon"
  install -Dm644 "$repo_root/packaging/icons/icon-512.png" "$appdir/usr/share/icons/hicolor/512x512/apps/$product.png"
  install -Dm644 "$repo_root/packaging/linux/$product.desktop" "$appdir/usr/share/applications/$product.desktop"
  cp "$repo_root/packaging/icons/icon-512.png" "$appdir/$product.png"
  cp "$repo_root/packaging/linux/$product.desktop" "$appdir/$product.desktop"
  cat > "$appdir/AppRun" <<'APPRUN'
#!/bin/sh
here="$(dirname "$(readlink -f "$0")")"
exec "$here/usr/bin/t3code-desktop" "$@"
APPRUN
  chmod 755 "$appdir/AppRun"

  local tool="$stage/appimagetool"
  curl -fsSL -o "$tool" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$(uname -m).AppImage"
  chmod 755 "$tool"
  ARCH="$appimage_arch" APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$appdir" \
    "$output_dir/$product-$version-${appimage_arch/aarch64/arm64}.AppImage"

  local root="$stage/deb"
  install -Dm755 "$binary_dir/t3code-desktop" "$root/opt/$product/t3code-desktop"
  install -Dm755 "$binary_dir/t3code-daemon" "$root/opt/$product/t3code-daemon"
  install -d "$root/usr/bin"
  ln -s "/opt/$product/t3code-desktop" "$root/usr/bin/$product-desktop"
  install -Dm644 "$repo_root/packaging/icons/icon-512.png" "$root/usr/share/icons/hicolor/512x512/apps/$product.png"
  sed -e "s|^Exec=.*|Exec=/opt/$product/t3code-desktop %U|" -e "s|^TryExec=.*|TryExec=/opt/$product/t3code-desktop|" \
    "$repo_root/packaging/linux/$product.desktop" > "$stage/$product.desktop"
  install -Dm644 "$stage/$product.desktop" "$root/usr/share/applications/$product.desktop"
  install -Dm644 "$repo_root/LICENSE" "$root/usr/share/doc/$product/copyright"
  install -d "$root/DEBIAN"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: $product
Version: ${version//-/\~}
Section: devel
Priority: optional
Architecture: $deb_arch
Maintainer: RestartFU <RestartFU@users.noreply.github.com>
Homepage: https://github.com/RestartFU/t3code-rs
Depends: libc6 (>= 2.35), libfontconfig1, libfreetype6, libvulkan1, libwayland-client0, libx11-xcb1, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Description: Unofficial Rust desktop for the T3 Code server
 A GPUI desktop app and a Rust front for the T3 Code server that answers
 reconnects without waiting on Node. Not affiliated with T3 Tools, Inc.
CONTROL
  dpkg-deb --root-owner-group --build "$root" "$output_dir/$product-$version-$deb_arch.deb"
}

mac() {
  local short_version="${version%%-*}"
  local app="$stage/$product.app"
  install -d "$app/Contents/MacOS" "$app/Contents/Resources"
  install -m755 "$binary_dir/t3code-desktop" "$app/Contents/MacOS/t3code-desktop"
  install -m755 "$binary_dir/t3code-daemon" "$app/Contents/MacOS/t3code-daemon"
  cp "$repo_root/packaging/icons/icon.icns" "$app/Contents/Resources/$product.icns"
  sed "s/@SHORT_VERSION@/$short_version/g" "$repo_root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
  printf 'APPL????' > "$app/Contents/PkgInfo"
  codesign --force --deep --sign - "$app"

  local volume="$stage/volume"
  install -d "$volume"
  cp -R "$app" "$volume/"
  ln -s /Applications "$volume/Applications"
  hdiutil create -volname "$product" -srcfolder "$volume" -ov -format UDZO \
    "$output_dir/$product-$version-$arch.dmg"
  ditto -c -k --sequesterRsrc --keepParent "$app" "$output_dir/$product-$version-$arch.zip"
}

win() {
  local makensis
  makensis="$(command -v makensis || true)"
  if [[ -z "$makensis" ]]; then
    for candidate in "/c/Program Files (x86)/NSIS/makensis.exe" "/c/Program Files/NSIS/makensis.exe"; do
      [[ -x "$candidate" ]] && makensis="$candidate" && break
    done
  fi
  [[ -n "$makensis" ]] || { echo "makensis not found" >&2; exit 1; }
  "$makensis" -V2 \
    "-DVERSION=$version" \
    "-DBINARY_DIR=$(cygpath -w "$binary_dir")" \
    "-DICON=$(cygpath -w "$repo_root/packaging/icons/icon.ico")" \
    "-DOUTPUT=$(cygpath -w "$output_dir/$product-$version-$arch.exe")" \
    "$(cygpath -w "$repo_root/packaging/windows/installer.nsi")"
}

"$platform"
ls -la "$output_dir"
