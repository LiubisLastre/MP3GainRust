# Corpus de pruebas

El corpus tiene dos partes:

1. **Fixtures sintéticos** (`tests/corpus/fixtures/`): MP3 generados por
   `mp3gain-harness` con frames MPEG Layer III silenciosos pero estructuralmente
   válidos. Sirven para probar parser, offsets de `global_gain`, etiquetas,
   límites y manejo de errores.
2. **Corpus real** (`tests/corpus/real/`): MP3 codificados con LAME 3.100 a
   partir de WAV sintéticos propios. Se usan para validar análisis ReplayGain y
   compatibilidad de etiquetas. Consulta
   [`real/README.md`](real/README.md).
3. **Corpus AAC/MP4** (`tests/corpus/aac/`): AAC-LC en M4A/MP4 codificados con
   FFmpeg 6.1.1 a partir de los mismos WAV sintéticos, más fixtures de rechazo
   y un fixture pre-etiquetado por el oráculo AACGain. Consulta
   [`aac/README.md`](aac/README.md).

## Fixtures sintéticos

Los frames sintéticos tienen `part2_3_length = 0` y `big_values = 0` en su side
info, por lo que decodifican silencio; el campo `global_gain` se inicializa a un
valor conocido. No sustituyen audio real para pruebas de sonoridad, pero
permiten verificar la mecánica de edición y los formatos.

| Archivo | MPEG | Bitrate | Sample rate | Canales/modo | Frames | Notas |
|---|---|---|---|---|---|---|
| `cbr_128_stereo_44100.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | Base CBR |
| `cbr_128_mono_44100.mp3` | 1 | 128 kbps | 44100 Hz | Mono | 120 | Side info mono |
| `cbr_192_joint_44100.mp3` | 1 | 192 kbps | 44100 Hz | Joint stereo | 120 | `-l` debe rechazarse |
| `cbr_128_stereo_48000.mp3` | 1 | 128 kbps | 48000 Hz | Estéreo | 120 | Otra frecuencia |
| `cbr_128_stereo_32000.mp3` | 1 | 128 kbps | 32000 Hz | Estéreo | 120 | Otra frecuencia |
| `mpeg2_64_stereo_22050.mp3` | 2 | 64 kbps | 22050 Hz | Estéreo | 200 | Side info MPEG2 |
| `mpeg25_32_stereo_11025.mp3` | 2.5 | 32 kbps | 11025 Hz | Estéreo | 200 | Side info MPEG2.5 |
| `vbr_mixed_xing_44100.mp3` | 1 | 128/160/192 | 44100 Hz | Estéreo | 160 | VBR + cabecera Xing con conteo de frames |
| `cbr_128_stereo_44100_id3v2.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | ID3v2.4 al inicio con TIT2 y TXXX ReplayGain/MP3GAIN |
| `cbr_128_stereo_44100_ape_id3v1.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | APEv2 con campos ReplayGain/MP3GAIN + campo desconocido + ID3v1 |
| `cbr_128_stereo_44100_gain_bounds.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | Ganancias cíclicas 0, 1, 128, 254, 255 |
| `cbr_128_stereo_44100_crc.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | Protección CRC presente y válida en todos los frames |
| `corrupt_truncated_frame.mp3` | — | — | — | — | — | Frame truncado a mitad |
| `not_mp3.bin` | — | — | — | — | — | Datos deterministas sin cabeceras MP3 |
| `unicode_canción_ñandú_日本語.mp3` | 1 | 128 kbps | 44100 Hz | Estéreo | 120 | Copia del caso base con nombre Unicode |

## Regeneración y verificación

El harness está integrado en el workspace como crate `mp3gain-harness`:

```sh
cargo run -p mp3gain-harness -- generate tests/corpus/fixtures
cargo run -p mp3gain-harness -- verify-corpus tests/corpus/fixtures
cargo run -p mp3gain-harness -- inspect tests/corpus/fixtures/cbr_128_stereo_44100.mp3
```

La generación es determinista: `verify-corpus` compara byte a byte todos los
fixtures y falla ante archivos ausentes, distintos o inesperados.

El corpus AAC/MP4 se regenera con `scripts/gen_aac_corpus.sh` (requiere FFmpeg
y, salvo `WAV_DIR`, cargo) y también está versionado; las pruebas no necesitan
FFmpeg. Sus golden se capturan con el oráculo AACGain construido por
`scripts/build_aac_oracle.sh` en Linux.

## Inspección y comparación

```sh
cargo run -p mp3gain-harness -- compare original.mp3 modificado.mp3 --gain-only
```

`inspect` muestra versión MPEG, layer, bitrate, sample rate, modo de canal,
cantidad de frames, ganancias por frame y etiquetas detectadas.

`compare --gain-only` verifica que dos archivos tengan la misma estructura de
frames y que todas las diferencias de bytes estén dentro de los bytes que ocupan
los campos `global_gain` (útil para probar `-g`/`-r` con `-s s`).
