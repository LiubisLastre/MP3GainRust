# ADR 0002 — Harness, oráculo legado y corpus real

- **Fecha:** 2026-12-17
- **Estado:** aceptado
- **Fase:** 1 (workspace, CI y harness)

## Contexto

La Fase 0 produjo un harness autónomo y un corpus sintético, pero las pruebas de
compatibilidad requieren comparar contra el binario legado. El `Makefile` legado
depende de `libmpg123-dev`; el proyecto Visual Studio no incluye `mpg123` y no
compila tal cual. El corpus real de audio tampoco estaba incorporado.

## Decisión

1. **Harness:** se migra a `crates/mp3gain-harness` como librería + binario
   `mp3gain-harness`, reutilizable por tests. Conserva `generate`, `inspect`,
   `compare` y añade `verify-corpus`, `generate-wav`, `capture-golden`,
   `verify-golden` y `check-golden`.
2. **Oráculo:** no se versionan binarios legados. En CI Ubuntu se compila
   `mp3gain` 1.6.2 con `build-essential` y `libmpg123-dev` mediante
   `make -C legacy/mp3gain mp3gain`. En local se usa `MP3GAIN_LEGACY_BIN`; si no
   está definido, las pruebas que lo requieren se omiten con aviso claro.
3. **Golden baselines:** se versionan en `tests/golden/` los resultados
   normalizados del legado (código de salida, hashes SHA-256 de los archivos de
   salida y salida estándar/error normalizada). Incluyen edición con clamp/wrap,
   lectura/escritura/borrado/undo de etiquetas y casos de error. La comparación de
   análisis numérico aplicará la tolerancia de 0,01 dB definida en
   `docs/01-compatibilidad.md` cuando se incorpore el parser de la Fase 2.
4. **Corpus real:** se genera a partir de WAV sintéticos propios con LAME 3.100
   y se versionan los MP3 pequeños en `tests/corpus/real/`. Las pruebas normales
   no dependen de LAME; el script de regeneración se documenta en
   `tests/corpus/real/README.md`.

## Consecuencias

- Windows/macOS pueden ejecutar las pruebas de corpus y de golden sin compilar el
  legado; Ubuntu CI valida la reproducibilidad contra el oráculo.
- La generación del corpus real es reproducible con la versión documentada del
  encoder; si cambia la versión, los bytes pueden variar y deben regenerarse y
  revisarse.
