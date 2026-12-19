#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?uso: package.sh <version> <out_dir> <binary_dir> [arch_label]}"
OUT_DIR="${2:-dist}"
BINARY_DIR="${3:?uso: package.sh <version> <out_dir> <binary_dir> [arch_label]}"
ARCH_LABEL="${4:-universal}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$ROOT_DIR/$OUT_DIR"
fi
if [[ "$BINARY_DIR" != /* ]]; then
  BINARY_DIR="$ROOT_DIR/$BINARY_DIR"
fi
mkdir -p "$OUT_DIR"

CLI="$BINARY_DIR/mp3gain"
GUI="$BINARY_DIR/mp3gain-gui"
if [[ ! -x "$CLI" || ! -x "$GUI" ]]; then
  echo "No se encontraron los binarios en $BINARY_DIR" >&2
  exit 1
fi
ICON_PNG="$ROOT_DIR/packaging/linux/mp3gain.png"
if [[ ! -f "$ICON_PNG" ]]; then
  echo "Falta el icono PNG: $ICON_PNG" >&2
  exit 1
fi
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

APP="$TMP_DIR/MP3Gain.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m 0755 "$GUI" "$APP/Contents/MacOS/mp3gain-gui"
install -m 0755 "$CLI" "$APP/Contents/MacOS/mp3gain"
sed "s/@VERSION@/$VERSION/g" "$SCRIPT_DIR/Info.plist.in" > "$APP/Contents/Info.plist"
for file in "${LICENSE_FILES[@]}"; do
  cp "$file" "$APP/Contents/Resources/"
done

ICONSET="$TMP_DIR/mp3gain.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/mp3gain.icns"

CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
if [[ "$CODESIGN_IDENTITY" == "-" ]]; then
  codesign --force --deep --sign - "$APP"
else
  codesign --force --deep --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$APP"
fi
codesign --verify --deep --strict "$APP"

DMG_STAGE="$TMP_DIR/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP" "$DMG_STAGE/"
ln -s /Applications "$DMG_STAGE/Applications"
DMG="$OUT_DIR/MP3Gain-${VERSION}-macos-${ARCH_LABEL}.dmg"
rm -f "$DMG"
hdiutil create -volname "MP3Gain ${VERSION}" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG" >/dev/null
echo "DMG: $DMG"
