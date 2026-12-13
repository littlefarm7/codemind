#!/usr/bin/env bash
# Build CodeMind.app (universal: Apple Silicon + Intel), then DMG and PKG.
#
# Optional signing/notarization (all from environment, nothing stored here):
#   MACOS_SIGN_IDENTITY      "Developer ID Application: Name (TEAMID)"
#   MACOS_INSTALLER_IDENTITY "Developer ID Installer: Name (TEAMID)"  (for the PKG)
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD   (app-specific password for notarytool)
# Without them the outputs are unsigned (fine for local testing).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/macos"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | cut -d'"' -f2)"
OUT="$ROOT/dist"
APP="$OUT/CodeMind.app"

rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" --target "$t" -p codemind-gui -p codemind-cli
done

rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
for b in codemind-gui codemind; do
  lipo -create -output "$APP/Contents/MacOS/$b" \
    "$ROOT/target/aarch64-apple-darwin/release/$b" "$ROOT/target/x86_64-apple-darwin/release/$b"
done
sed "s/@VERSION@/$VERSION/g" "$HERE/Info.plist" > "$APP/Contents/Info.plist"

# Icon: render the PNG at every size iconutil expects.
ICONSET="$OUT/CodeMind.iconset"; rm -rf "$ICONSET"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s "$ROOT/assets/codemind-512.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s*2)); sips -z $d $d "$ROOT/assets/codemind-512.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/CodeMind.icns"

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --entitlements "$HERE/entitlements.plist" \
    --sign "$MACOS_SIGN_IDENTITY" "$APP/Contents/MacOS/codemind"
  codesign --force --options runtime --timestamp --entitlements "$HERE/entitlements.plist" \
    --sign "$MACOS_SIGN_IDENTITY" "$APP"
  codesign --verify --strict --verbose=2 "$APP"
fi

notarize() {
  if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
    xcrun notarytool submit "$1" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$1"
  fi
}

# DMG with an Applications link.
DMG="$OUT/CodeMind-$VERSION-macos-universal.dmg"
STAGE="$OUT/dmg"; rm -rf "$STAGE"; mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"; ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"; hdiutil create -volname "CodeMind" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
[ -n "${MACOS_SIGN_IDENTITY:-}" ] && codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$DMG"
notarize "$DMG"

# PKG (installs into /Applications and links the CLI into /usr/local/bin).
PKG="$OUT/CodeMind-$VERSION-macos-universal.pkg"
SCRIPTS="$OUT/pkg-scripts"; rm -rf "$SCRIPTS"; mkdir -p "$SCRIPTS"
cat > "$SCRIPTS/postinstall" <<'POST'
#!/bin/sh
mkdir -p /usr/local/bin
ln -sf /Applications/CodeMind.app/Contents/MacOS/codemind /usr/local/bin/codemind
exit 0
POST
chmod +x "$SCRIPTS/postinstall"
PKGROOT="$OUT/pkgroot"; rm -rf "$PKGROOT"; mkdir -p "$PKGROOT/Applications"; cp -R "$APP" "$PKGROOT/Applications/"
SIGN_ARGS=(); [ -n "${MACOS_INSTALLER_IDENTITY:-}" ] && SIGN_ARGS=(--sign "$MACOS_INSTALLER_IDENTITY")
pkgbuild --root "$PKGROOT" --identifier io.github.littlefarm7.CodeMind --version "$VERSION" \
  --scripts "$SCRIPTS" --install-location / ${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"} "$PKG"
notarize "$PKG"
echo "Criados: $DMG e $PKG"
