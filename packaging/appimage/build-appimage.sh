#!/usr/bin/env bash
# Build an AppImage for the current architecture.
# Needs: cargo, curl. Downloads appimagetool if not present.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ARCH="$(uname -m)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | cut -d'"' -f2)"
OUT="$ROOT/dist"
APPDIR="$OUT/CodeMind.AppDir"
ID=io.github.littlefarm7.CodeMind

cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" -p codemind-gui -p codemind-cli

rm -rf "$APPDIR" && mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo" "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m755 "$ROOT/target/release/codemind-gui" "$ROOT/target/release/codemind" "$APPDIR/usr/bin/"
install -m644 "$ROOT/packaging/linux/$ID.desktop" "$APPDIR/usr/share/applications/"
install -m644 "$ROOT/packaging/linux/$ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$ID.appdata.xml"
install -m644 "$ROOT/packaging/linux/$ID.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/"
ln -sf "usr/share/applications/$ID.desktop" "$APPDIR/$ID.desktop"
ln -sf "usr/share/icons/hicolor/scalable/apps/$ID.svg" "$APPDIR/$ID.svg"
ln -sf "$ID.svg" "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
# `codemind` subcommand runs the CLI: ./CodeMind.AppImage cli chat
if [ "$1" = "cli" ]; then shift; exec "$HERE/usr/bin/codemind" "$@"; fi
exec "$HERE/usr/bin/codemind-gui" "$@"
RUN
chmod +x "$APPDIR/AppRun"

# Kept outside the output folder so the tool is not published with the packages.
TOOL_DIR="${CARGO_TARGET_DIR:-target}/appimage-tools"; mkdir -p "$TOOL_DIR"
TOOL="$TOOL_DIR/appimagetool-$ARCH.AppImage"
if [ ! -x "$TOOL" ]; then
  curl -fsSL -o "$TOOL" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
  chmod +x "$TOOL"
fi
# Update information lets AppImageUpdate find new releases on GitHub.
UPDATE="gh-releases-zsync|littlefarm7|codemind|latest|CodeMind-*-$ARCH.AppImage.zsync"
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -u "$UPDATE" "$APPDIR" "$OUT/CodeMind-$VERSION-$ARCH.AppImage"
echo "Criado: $OUT/CodeMind-$VERSION-$ARCH.AppImage"
