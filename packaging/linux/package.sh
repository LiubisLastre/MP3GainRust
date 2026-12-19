#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?uso: package.sh <version> <target_dir> <out_dir>}"
TARGET_DIR="${2:-target/release}"
OUT_DIR="${3:-dist}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
if [[ "$TARGET_DIR" != /* ]]; then
  TARGET_DIR="$ROOT_DIR/$TARGET_DIR"
fi
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$ROOT_DIR/$OUT_DIR"
fi
mkdir -p "$OUT_DIR"

CLI="$TARGET_DIR/mp3gain"
GUI="$TARGET_DIR/mp3gain-gui"
if [[ ! -x "$CLI" ]]; then
  echo "No se encontró el binario CLI: $CLI" >&2
  exit 1
fi
if [[ ! -x "$GUI" ]]; then
  echo "No se encontró el binario GUI: $GUI" >&2
  exit 1
fi

ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
case "$ARCH" in
  amd64) APPIMAGE_ARCH="x86_64" ;;
  arm64) APPIMAGE_ARCH="aarch64" ;;
  *) APPIMAGE_ARCH="$ARCH" ;;
esac
DEB_VERSION="${VERSION//-/\~}-1"
DATE_UTC="$(date -u +%Y-%m-%d)"
LICENSE_FILES=(
  "$ROOT_DIR/LICENSE"
  "$ROOT_DIR/LICENSE-GPL-2.0"
  "$ROOT_DIR/LICENSE-LGPL-2.1"
  "$ROOT_DIR/NOTICE"
  "$ROOT_DIR/README.md"
  "$ROOT_DIR/README.en.md"
)
for file in "${LICENSE_FILES[@]}"; do
  if [[ ! -f "$file" ]]; then
    echo "Falta el archivo requerido: $file" >&2
    exit 1
  fi
done

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

render_metainfo() {
  local destination="$1"
  sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$DATE_UTC/g" \
    "$SCRIPT_DIR/io.github.mp3gain.MP3Gain.metainfo.xml.in" > "$destination"
}

# 1. Tarball solo con la CLI.
TAR_STAGE="$TMP_DIR/tarball"
mkdir -p "$TAR_STAGE"
install -m 0755 "$CLI" "$TAR_STAGE/mp3gain"
for file in "${LICENSE_FILES[@]}"; do
  cp "$file" "$TAR_STAGE/"
done
tar -C "$TAR_STAGE" -czf "$OUT_DIR/mp3gain-$VERSION-linux-$APPIMAGE_ARCH-cli.tar.gz" .

# 2. Paquete .deb con GUI, CLI, escritorio, AppStream e icono.
DEB_ROOT="$TMP_DIR/deb"
mkdir -p \
  "$DEB_ROOT/DEBIAN" \
  "$DEB_ROOT/usr/bin" \
  "$DEB_ROOT/usr/share/applications" \
  "$DEB_ROOT/usr/share/metainfo" \
  "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps" \
  "$DEB_ROOT/usr/share/doc/mp3gain"
install -m 0755 "$CLI" "$DEB_ROOT/usr/bin/mp3gain"
install -m 0755 "$GUI" "$DEB_ROOT/usr/bin/mp3gain-gui"
install -m 0644 "$SCRIPT_DIR/io.github.mp3gain.MP3Gain.desktop" \
  "$DEB_ROOT/usr/share/applications/io.github.mp3gain.MP3Gain.desktop"
render_metainfo "$DEB_ROOT/usr/share/metainfo/io.github.mp3gain.MP3Gain.metainfo.xml"
install -m 0644 "$SCRIPT_DIR/mp3gain.png" \
  "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps/mp3gain.png"
for file in "${LICENSE_FILES[@]}"; do
  cp "$file" "$DEB_ROOT/usr/share/doc/mp3gain/"
done
cat > "$DEB_ROOT/usr/share/doc/mp3gain/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: MP3Gain
Source: MP3Gain/AACGain Rust rewrite

Files: *
Copyright: 2001-2009 Glen Sawyer; 2004-2010 David Lasker, Altos Design, Inc.; Rust rewrite contributors
License: GPL-2.0-or-later or LGPL-2.1-or-later
 See LICENSE-GPL-2.0 and LICENSE-LGPL-2.1 in this directory.
EOF
INSTALLED_SIZE="$(du -sk "$DEB_ROOT/usr" | cut -f1)"
cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: mp3gain
Version: $DEB_VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Maintainer: MP3Gain Rust rewrite contributors <noreply@example.invalid>
Installed-Size: $INSTALLED_SIZE
Depends: libc6, libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libxcb1
Recommends: libvulkan1, xdg-desktop-portal
Description: lossless ReplayGain normalizer for MP3 and AAC/M4A
 MP3Gain adjusts the loudness of MP3 and AAC/M4A files without re-encoding
 audio by modifying only the global gain fields and ReplayGain tags.
 Classic mode is compatible with MP3Gain 1.6.2; an optional EBU R128 /
 ReplayGain 2.0 mode with true peak is also provided.
EOF
chmod 0644 "$DEB_ROOT/DEBIAN/control"
DEB_FILE="$OUT_DIR/mp3gain_${DEB_VERSION}_${ARCH}.deb"
rm -f "$DEB_FILE"
if ! dpkg-deb --root-owner-group --build "$DEB_ROOT" "$DEB_FILE" >/dev/null 2>&1; then
  rm -f "$DEB_FILE"
  dpkg-deb --build "$DEB_ROOT" "$DEB_FILE" >/dev/null
fi

# 3. AppImage con GUI y CLI.
APPDIR="$TMP_DIR/MP3Gain.AppDir"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/metainfo" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/doc/mp3gain"
install -m 0755 "$CLI" "$APPDIR/usr/bin/mp3gain"
install -m 0755 "$GUI" "$APPDIR/usr/bin/mp3gain-gui"
install -m 0755 "$SCRIPT_DIR/AppRun" "$APPDIR/AppRun"
install -m 0644 "$SCRIPT_DIR/io.github.mp3gain.MP3Gain.desktop" \
  "$APPDIR/io.github.mp3gain.MP3Gain.desktop"
install -m 0644 "$SCRIPT_DIR/io.github.mp3gain.MP3Gain.desktop" \
  "$APPDIR/usr/share/applications/io.github.mp3gain.MP3Gain.desktop"
render_metainfo "$APPDIR/usr/share/metainfo/io.github.mp3gain.MP3Gain.metainfo.xml"
install -m 0644 "$SCRIPT_DIR/mp3gain.png" "$APPDIR/mp3gain.png"
install -m 0644 "$SCRIPT_DIR/mp3gain.png" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps/mp3gain.png"
for file in "${LICENSE_FILES[@]}"; do
  cp "$file" "$APPDIR/usr/share/doc/mp3gain/"
done

if [[ "${SKIP_APPIMAGE:-0}" == "1" ]]; then
  echo "AppImage omitida (SKIP_APPIMAGE=1)"
else
  APPIMAGETOOL="${APPIMAGETOOL:-appimagetool}"
  if [[ ! -x "$APPIMAGETOOL" ]] && ! command -v "$APPIMAGETOOL" >/dev/null 2>&1; then
    echo "appimagetool no encontrado; define APPIMAGETOOL o instala appimagetool" >&2
    exit 1
  fi
  APPIMAGE_OUT="$OUT_DIR/MP3Gain-${VERSION}-linux-${APPIMAGE_ARCH}.AppImage"
  rm -f "$APPIMAGE_OUT"
  APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$APPIMAGE_ARCH" \
    "$APPIMAGETOOL" "$APPDIR" "$APPIMAGE_OUT"
fi

echo "Empaquetado Linux completado en $OUT_DIR"
