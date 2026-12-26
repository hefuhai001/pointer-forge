#!/usr/bin/env bash
set -euo pipefail

VERSION="${VERSION:-0.1.0}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN_DIR="${BIN_DIR:-$ROOT/target/release}"
DIST="${DIST:-$ROOT/dist}"
STAGE="$DIST/linux/PointerForge-$VERSION-linux-x64"
DEB_ROOT="$DIST/linux/deb-root"

rm -rf "$STAGE" "$DEB_ROOT"
mkdir -p "$STAGE" "$DEB_ROOT/DEBIAN" "$DEB_ROOT/usr/bin" "$DEB_ROOT/usr/share/applications" "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps"

cp "$BIN_DIR/pointerforge" "$STAGE/pointerforge"
cp "$BIN_DIR/pf" "$STAGE/pf"
cp "$ROOT/README.md" "$STAGE/README.md"
cp "$ROOT/packaging/linux/pointerforge.desktop" "$STAGE/pointerforge.desktop"
cp "$ROOT/packaging/assets/pointerforge.png" "$STAGE/pointerforge.png"
chmod +x "$STAGE/pointerforge" "$STAGE/pf"

tar -C "$STAGE" -czf "$DIST/PointerForge-$VERSION-linux-x64.tar.gz" .

cp "$BIN_DIR/pointerforge" "$DEB_ROOT/usr/bin/pointerforge"
cp "$BIN_DIR/pf" "$DEB_ROOT/usr/bin/pf"
cp "$ROOT/packaging/linux/pointerforge.desktop" "$DEB_ROOT/usr/share/applications/pointerforge.desktop"
cp "$ROOT/packaging/assets/pointerforge.png" "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps/pointerforge.png"
chmod +x "$DEB_ROOT/usr/bin/pointerforge" "$DEB_ROOT/usr/bin/pf"

INSTALLED_SIZE="$(du -sk "$DEB_ROOT/usr" | cut -f1)"
cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: pointerforge
Version: $VERSION
Section: graphics
Priority: optional
Architecture: amd64
Maintainer: PointerForge contributors <pointerforge@example.invalid>
Installed-Size: $INSTALLED_SIZE
Depends: libc6 (>= 2.39), libgcc-s1, libx11-6, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libgl1, libegl1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxcb1, libfontconfig1
Description: Cross-platform cursor theme studio
 PointerForge is a desktop application and command-line tool for creating,
 editing, importing, exporting, and applying mouse cursor themes.
EOF

dpkg-deb --root-owner-group --build "$DEB_ROOT" "$DIST/PointerForge-$VERSION-linux-x64.deb"
echo "Packaged:"
ls -lh "$DIST/PointerForge-$VERSION-linux-x64.tar.gz" "$DIST/PointerForge-$VERSION-linux-x64.deb"
