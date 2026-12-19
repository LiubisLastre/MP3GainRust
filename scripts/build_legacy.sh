#!/usr/bin/env bash
# Construye el binario legado mp3gain 1.6.2 como oráculo de compatibilidad.
#
# Requisitos en Linux/WSL:
#   - build-essential
#   - libmpg123-dev
#
# Uso:
#   scripts/build_legacy.sh [directorio_salida]
#
# El binario resultante se copia a <directorio_salida>/mp3gain (por defecto
# target/legacy/mp3gain). No se ejecuta nada destructivo sobre el código legado:
# la compilación se hace sobre una copia temporal.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out_dir="${1:-$root/target/legacy}"

if ! command -v make >/dev/null 2>&1 || ! command -v cc >/dev/null 2>&1; then
  echo "error: se requieren make y un compilador C (build-essential)" >&2
  exit 1
fi

if ! printf '#include <mpg123.h>\n' | cc -E - >/dev/null 2>&1; then
  echo "error: no se encontró mpg123.h; instala libmpg123-dev" >&2
  exit 1
fi

mkdir -p "$out_dir"
src_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$src_dir"
}
trap cleanup EXIT

cp -a "$root/legacy/mp3gain/." "$src_dir/"
make -C "$src_dir" mp3gain
cp "$src_dir/mp3gain" "$out_dir/mp3gain"
chmod +x "$out_dir/mp3gain"

echo "Oráculo legado construido en $out_dir/mp3gain"
"$out_dir/mp3gain" -v 2>&1 | head -n 1
