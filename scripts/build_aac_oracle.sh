#!/usr/bin/env bash
# Construye el oráculo AACGain 1.9 (legacy/aacgain/ de este repositorio)
# enlazado con mp3gain 1.6.2 (legacy/mp3gain/ del repositorio, con -DAACGAIN y
# libmpg123).
#
# Fuentes externas fijadas y verificadas por SHA-256:
#   - FAAD2 2.7 (tag oficial FAAD2_2_7 del repositorio knik0/faad2)
#   - mp4v2 r355 (snapshot de Google Code usado por AACGain 1.9)
#
# Requisitos en Linux (por ejemplo Ubuntu 24.04):
#   build-essential autoconf automake libtool-bin pkg-config libmpg123-dev
#   bzip2 curl patch ca-certificates texinfo
#
# Uso:
#   scripts/build_aac_oracle.sh [directorio_salida]
#
# Variables opcionales:
#   FAAD2_TARBALL=/ruta/faad2.tar.gz      usa una copia local en vez de descargar
#   MP4V2_TARBALL=/ruta/mp4v2.tar.bz2     usa una copia local en vez de descargar
#   FAAD2_URL / FAAD2_SHA256              sobrescriben URL y hash esperados
#   MP4V2_URL / MP4V2_SHA256              sobrescriben URL y hash esperados
#   JOBS=N                                paralelismo de make (por defecto 2)
#
# El binario resultante se copia a <directorio_salida>/aacgain (por defecto
# target/legacy/aacgain). No se modifica el código legado del repositorio: la
# compilación se hace sobre copias temporales.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out_dir="${1:-$root/target/legacy}"
jobs="${JOBS:-2}"

FAAD2_URL="${FAAD2_URL:-https://github.com/knik0/faad2/archive/refs/tags/FAAD2_2_7.tar.gz}"
FAAD2_SHA256="${FAAD2_SHA256:-939744dd2f72067fe9dccacf9077a4d4d4f7cf8bb3c4dead731419283fc55e79}"
MP4V2_URL="${MP4V2_URL:-https://storage.googleapis.com/google-code-archive-downloads/v2/code.google.com/mp4v2/mp4v2-trunk-r355.tar.bz2}"
MP4V2_SHA256="${MP4V2_SHA256:-5b7d4e62df506b1246463da82cc2f02415eb462e6ccd5848f98f5cdcfc1f3d4f}"

need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "error: no se encontró '$1'; instala las dependencias indicadas en la cabecera" >&2
    exit 1
  fi
}

for tool in gcc g++ make autoreconf patch tar sha256sum; do
  need "$tool"
done

if ! printf '#include <mpg123.h>\n' | gcc -E - >/dev/null 2>&1; then
  echo "error: no se encontró mpg123.h; instala libmpg123-dev" >&2
  exit 1
fi

fetch() {
  local url="$1"
  local expected="$2"
  local dest="$3"
  local override="${4:-}"
  if [ -n "$override" ] && [ -f "$override" ]; then
    cp "$override" "$dest"
  elif command -v curl >/dev/null 2>&1; then
    curl -L --fail --silent --show-error -o "$dest" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$dest" "$url"
  else
    echo "error: se requiere curl o wget para descargar $url" >&2
    exit 1
  fi
  if ! echo "$expected  $dest" | sha256sum -c - >/dev/null 2>&1; then
    echo "error: el SHA-256 de $dest no coincide con el esperado ($expected)" >&2
    exit 1
  fi
}

work="$(mktemp -d)"
cleanup() {
  rm -rf "$work"
}
trap cleanup EXIT

echo "Descargando y verificando FAAD2 2.7 y mp4v2 r355..."
fetch "$FAAD2_URL" "$FAAD2_SHA256" "$work/faad2.tar.gz" "${FAAD2_TARBALL:-}"
fetch "$MP4V2_URL" "$MP4V2_SHA256" "$work/mp4v2.tar.bz2" "${MP4V2_TARBALL:-}"

cp -a "$root/legacy/aacgain" "$root/legacy/mp3gain" "$work/"
mkdir -p "$work/faad2" "$work/mp4v2" "$work/build"
tar -xzf "$work/faad2.tar.gz" -C "$work/faad2" --strip-components=1
tar -xjf "$work/mp4v2.tar.bz2" -C "$work/mp4v2" --strip-components=1

echo "Aplicando parches de AACGain y de compilador moderno..."
# El parche de AACGain usa rutas "../mp4v2/...". Las versiones modernas de
# patch rechazan rutas con "..", así que se reescriben para aplicarlo desde la
# raíz del árbol temporal.
sed -e 's#^--- \.\./mp4v2/#--- mp4v2/#' -e 's#^+++ \.\./mp4v2/#+++ mp4v2/#' \
  "$work/aacgain/mp4v2.patch" > "$work/mp4v2-aacgain.patch"
(cd "$work" && patch --batch -p0 < "$work/mp4v2-aacgain.patch")
(cd "$work" && patch --batch -p0 < "$root/scripts/aac-oracle-patches/mp4v2-modern-compiler.patch")

run_logged() {
  local log="$1"
  shift
  if ! "$@" >"$log" 2>&1; then
    echo "error: falló '$*'; últimas líneas de $log:" >&2
    tail -n 40 "$log" >&2 || true
    exit 1
  fi
}

echo "Compilando FAAD2 2.7..."
(
  cd "$work/faad2"
  run_logged "$work/faad2-autoreconf.log" autoreconf -fiv
  run_logged "$work/faad2-configure.log" ./configure --disable-shared --enable-static --without-xmms
  run_logged "$work/faad2-make.log" make -C libfaad -j"$jobs"
)

echo "Compilando mp4v2 r355..."
(
  cd "$work/mp4v2"
  run_logged "$work/mp4v2-configure.log" ./configure --disable-shared --enable-static
  run_logged "$work/mp4v2-make.log" make libmp4v2.la -j"$jobs"
)

echo "Compilando aacgain 1.9 + mp3gain 1.6.2..."
inc=(
  -I"$work/faad2"
  -I"$work/faad2/libfaad"
  -I"$work/faad2/include"
  -I"$work/mp4v2/include"
  -I"$work/mp4v2"
  -I"$work/mp3gain"
  -I"$work/aacgain"
)

for src in decoder syntax; do
  gcc -O2 -DHAVE_CONFIG_H -DHAVE_MEMCPY "${inc[@]}" \
    -c "$work/aacgain/$src.c" -o "$work/build/$src.o"
done
for src in mp3gain gain_analysis apetag id3tag rg_error; do
  gcc -O2 -DHAVE_MEMCPY -DAACGAIN "${inc[@]}" \
    -c "$work/mp3gain/$src.c" -o "$work/build/$src.o"
done
for src in aacgain MP4MetaFile; do
  g++ -O2 -DHAVE_CONFIG_H -DHAVE_MEMCPY "${inc[@]}" \
    -c "$work/aacgain/$src.cpp" -o "$work/build/$src.o"
done

g++ -O2 -o "$work/aacgain-bin" "$work/build"/*.o \
  "$work/faad2/libfaad/.libs/libfaad.a" \
  "$work/mp4v2/.libs/libmp4v2.a" \
  -lmpg123 -lm

mkdir -p "$out_dir"
cp "$work/aacgain-bin" "$out_dir/aacgain"
chmod +x "$out_dir/aacgain"

echo "Oráculo AACGain construido en $out_dir/aacgain"
"$out_dir/aacgain" -v 2>&1 | head -n 1
