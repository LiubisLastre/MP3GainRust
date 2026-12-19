# Golden AAC/MP4

Baselines de compatibilidad capturados con el oráculo AACGain 1.9 + mp3gain
1.6.2 (`scripts/build_aac_oracle.sh`, FAAD2 2.7 y mp4v2 r355 con parches)
sobre `tests/corpus/aac/`. El manifiesto tiene el mismo formato de 11 columnas
que los golden MP3 de `tests/golden/`.

## Casos (25)

- `aac_analyze_o__*` (10): análisis `-q -s s -o` sobre la base estéreo,
  faststart, VBR, 48 kHz, mono, ruido, 5.1, con metadatos, vídeo con un track
  de audio y nombre Unicode.
- `aac_peak_x_o__*` (2): solo máxima amplitud (`-x`) sobre estéreo y 5.1.
- `aac_edit_plus5__*`, `aac_edit_minus5__*`: edición directa `-g ±5` sin
  etiquetas.
- `aac_edit_wrap_error__*`: desbordamiento 0–255 con `-g 200`; error legado
  `Wrap while modifying gain` y archivo intacto.
- `aac_apply_track_no_tags__*`: `-q -s s -r` (análisis + aplicación sin
  etiquetas).
- `aac_apply_track_with_tags__*`: `-q -r` (aplicación con etiquetas `ilst`).
- `aac_tag_write_direct__*`: `-q -g 5` (ganancia + etiqueta `undo`).
- `aac_tag_read_o__tagged`, `aac_tag_delete__tagged`, `aac_undo__tagged` sobre
  el fixture pre-etiquetado.
- `aac_error_alac`, `aac_error_multi_audio`, `aac_error_not_mp4`,
  `aac_error_drm_m4p`: rechazos con código de salida 1, stdout y stderr
  normalizados.

## Determinismo de las salidas

mp4v2 actualiza `mvhd.modificationTime` al reescribir el contenedor, por lo que
el hash de las salidas AAC no es determinista byte a byte entre ejecuciones
separadas en el tiempo. El harness calcula el `output_sha256` de los archivos
`.m4a`, `.mp4` y `.m4p` poniendo a cero los tiempos de creación y modificación
de `mvhd`, `tkhd` y `mdhd` (nota registrada en `ENVIRONMENT.txt`). El resto de
bytes (muestras, `global_gain`, `ilst`, tablas del contenedor) se compara de
forma exacta. Para el oráculo esto permite reproducción 25/25.

## Mezcla MP3+AAC

El álbum mixto del motor se contrasta con el oráculo ejecutando:

```sh
aacgain -q -s s -o tests/corpus/real/mpeg1_44100_stereo_cbr_128.mp3 \
  tests/corpus/aac/aac_stereo_44100_lc_128k.m4a
```

Valores esperados: pista MP3 -8,340000 dB (16722.539062, 132/210), pista AAC
-8,850000 dB (28957.867188, 106/187) y álbum -8,840000 dB (-6 pasos,
28957.867188, 106/210). La prueba `mixed_mp3_aac_album_matches_oracle` de
[`crates/mp3gain-aac/tests/engine_analysis.rs`](../../crates/mp3gain-aac/tests/engine_analysis.rs)
los verifica.

## Tolerancias

- Columnas de análisis `dB gain`, `Max Amplitude`, `Album dB gain` y
  `Album Max Amplitude`: ±0,01. Las columnas enteras (`MP3 gain`, `Max/Min
  global_gain`) son exactas.
- Edición/undo: además de la equivalencia funcional, las pruebas del motor
  ([`crates/mp3gain-aac/tests/engine_edit.rs`](../../crates/mp3gain-aac/tests/engine_edit.rs))
  comparan el hash SHA-256 normalizado de la salida con el `output_sha256` del
  oráculo: aplicar `-r` con etiquetas (`34ca1465…`), undo sobre el fixture
  etiquetado (`6f25a702…`) y borrar etiquetas (`461b3130…`).

## Verificación

```sh
# Coherencia interna (no requiere oráculo)
cargo run -p mp3gain-harness -- verify-aac-golden tests/golden-aac

# Reproducción con el oráculo AACGain construido en Linux
cargo run -p mp3gain-harness -- check-aac-golden \
  target/legacy/aacgain tests/corpus tests/golden-aac

# Verificación con la CLI Rust (25 casos + pruebas extra de mezcla y switches)
cargo test -p mp3gain-cli --test golden_aac_compat
cargo run -p mp3gain-harness -- check-aac-golden \
  target/debug/mp3gain tests/corpus tests/golden-aac

# Recaptura (solo si cambia el corpus o el oráculo)
cargo run -p mp3gain-harness -- capture-aac-golden \
  target/legacy/aacgain tests/corpus tests/golden-aac
```
