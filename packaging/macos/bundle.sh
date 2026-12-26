#!/usr/bin/env bash
set -euo pipefail

VERSION="${VERSION:-0.1.0}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN_DIR="${BIN_DIR:-$ROOT/target/release}"
DIST="${DIST:-$ROOT/dist}"
ARCH="${ARCH:-$(uname -m)}"
APP="$DIST/macos/PointerForge.app"
CONTENTS="$APP/Contents"
MACOS="$CONTENTS/MacOS"
RESOURCES="$CONTENTS/Resources"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "bundle.sh must run on macOS (needs iconutil, sips, codesign, ditto)." >&2
  exit 1
fi

rm -rf "$APP"
mkdir -p "$MACOS" "$RESOURCES"

cp "$BIN_DIR/pointerforge" "$MACOS/pointerforge"
cp "$BIN_DIR/pf" "$MACOS/pf"
cp "$ROOT/README.md" "$RESOURCES/README.md"
cp "$ROOT/packaging/macos/Info.plist" "$CONTENTS/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$CONTENTS/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$CONTENTS/Info.plist"
chmod +x "$MACOS/pointerforge" "$MACOS/pf"

ICON_PNG="$ROOT/packaging/assets/pointerforge.png"
if [[ -f "$ICON_PNG" ]] && command -v sips >/dev/null && command -v iconutil >/dev/null; then
  ICONSET="$DIST/macos/pointerforge.iconset"
  rm -rf "$ICONSET"
  mkdir -p "$ICONSET"
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET" -o "$RESOURCES/pointerforge.icns"
  rm -rf "$ICONSET"
fi

if command -v codesign >/dev/null; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true
fi

ZIP="$DIST/PointerForge-$VERSION-macos-$ARCH.zip"
DMG="$DIST/PointerForge-$VERSION-macos-$ARCH.dmg"
rm -f "$ZIP" "$DMG"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
if command -v hdiutil >/dev/null; then
  hdiutil create -volname "PointerForge" -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
fi
echo "Packaged:"
ls -lh "$ZIP" "$DMG" 2>/dev/null || true
