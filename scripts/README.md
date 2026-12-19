# Scripts de desarrollo

El harness autónomo de la Fase 0 fue migrado al crate
[`crates/mp3gain-harness`](../crates/mp3gain-harness) y se invoca con
`cargo run -p mp3gain-harness -- <subcomando>`. El archivo
`scripts/mp3gain_harness.rs` se eliminó para evitar duplicidad.

## `build_legacy.sh`

Construye el oráculo `mp3gain` 1.6.2 en Linux/WSL a partir de `legacy/mp3gain/`.

Requisitos:

- `build-essential`
- `libmpg123-dev`

Uso:

```sh
bash scripts/build_legacy.sh
export MP3GAIN_LEGACY_BIN="$PWD/target/legacy/mp3gain"
```

El script compila sobre una copia temporal del código legado y copia el binario
resultante a `target/legacy/mp3gain` (o al directorio indicado como argumento).
No se versiona ningún binario legado.

## `gen_real_corpus.sh`

Regenera el corpus real de `tests/corpus/real/` usando LAME 3.100 y los WAV
deterministas que genera `mp3gain-harness generate-wav`.

```sh
bash scripts/gen_real_corpus.sh
```

Las pruebas normales no requieren ejecutar este script: los MP3 resultantes se
versionan. Si cambia la versión de LAME, los bytes pueden variar y deben
revisarse y documentarse en [`tests/corpus/real/README.md`](../tests/corpus/real/README.md).

## Subcomandos del harness

```sh
cargo run -p mp3gain-harness -- generate <directorio>
cargo run -p mp3gain-harness -- verify-corpus <directorio>
cargo run -p mp3gain-harness -- generate-wav <directorio>
cargo run -p mp3gain-harness -- inspect <archivo.mp3>
cargo run -p mp3gain-harness -- compare <a> <b> [--gain-only]
cargo run -p mp3gain-harness -- capture-golden <binario> <corpus-root> <golden-dir>
cargo run -p mp3gain-harness -- verify-golden <golden-dir>
cargo run -p mp3gain-harness -- check-golden <binario> <corpus-root> <golden-dir>
cargo run -p mp3gain-harness -- verify-phase2-golden <corpus-root> <golden-dir>
```

`verify-phase2-golden` valida los 101 casos golden de la Fase 2 (edición,
errores, análisis y peak) ejecutando directamente las librerías del workspace.
Los targets de fuzzing viven en `fuzz/` y se ejecutan con `cargo +nightly fuzz
run <scan|edit>`.

### Golden baselines

Con el oráculo legado disponible:

```sh
# Verificar coherencia interna de los baselines versionados
cargo run -p mp3gain-harness -- verify-golden tests/golden

# Capturar de nuevo (revisar el diff antes de commitear)
cargo run -p mp3gain-harness -- capture-golden \
  "$MP3GAIN_LEGACY_BIN" tests/corpus tests/golden

# Comprobar un binario (legado o candidato) contra los baselines
cargo run -p mp3gain-harness -- check-golden \
  "$MP3GAIN_LEGACY_BIN" tests/corpus tests/golden
```

En tests, `MP3GAIN_LEGACY_BIN` activa las comprobaciones en vivo; si no está
definido, la prueba correspondiente se omite con un aviso claro.
