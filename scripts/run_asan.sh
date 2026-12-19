#!/usr/bin/env bash
# Ejecuta las pruebas de mp3gain-aac con AddressSanitizer en el vendor C/C++.
#
# Solo instrumenta el código C/C++ (FAAD2, mp4v2, decoder.c/syntax.c y shim);
# el código Rust se enlaza con la misma runtime de ASan. Requiere Linux/macOS
# con GCC o Clang y los tests del crate AAC.
set -euo pipefail

cd "$(dirname "$0")/.."

export CFLAGS="${CFLAGS:-} -O1 -g -fsanitize=address -fno-omit-frame-pointer"
export CXXFLAGS="${CXXFLAGS:-} -O1 -g -fsanitize=address -fno-omit-frame-pointer"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-fsanitize=address"
export ASAN_OPTIONS="${ASAN_OPTIONS:-detect_leaks=0:abort_on_error=1:strict_string_checks=1}"
# Directorio de build aislado por defecto; CI puede fijar CARGO_TARGET_DIR.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-asan}"

cargo test -p mp3gain-aac --tests "$@"
