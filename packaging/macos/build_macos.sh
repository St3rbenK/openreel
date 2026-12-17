#!/usr/bin/env bash
# Build OpenReel.app and a DMG for macOS.
# Usage: packaging/macos/build_macos.sh [path/to/openreel-binary]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed -E 's/.*"(.*)"/\1/')"
BIN="${1:-$ROOT/target/release/openreel}"
ARCH="${DMG_ARCH:-$(uname -m)}"
if [ ! -x "$BIN" ]; then
  echo "Binary not found: $BIN" >&2
  exit 1
fi

APP="$ROOT/packaging/macos/OpenReel.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/openreel"
chmod +x "$APP/Contents/MacOS/openreel"
cp "$ROOT/packaging/macos/Info.plist" "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP/Contents/Info.plist"
cp "$ROOT/packaging/icons/icon.icns" "$APP/Contents/Resources/icon.icns"

# Ad-hoc signature so Apple Silicon accepts the app and Gatekeeper can open it.
if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP"
fi

OUT_DIR="$ROOT/dist"
mkdir -p "$OUT_DIR"
DMG="$OUT_DIR/OpenReel-macos-${ARCH}.dmg"
rm -f "$DMG"
STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/OpenReel.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "OpenReel" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
echo "$DMG"
